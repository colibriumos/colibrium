//! Asks Hyprland about its windows, workspaces and monitors.
use crate::surface;
use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use std::{
    cell::RefCell,
    env, fs,
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

/// How often to look again while a floating window is showing.
const AGAIN: Duration = Duration::from_secs(1);

/// Events that never change which windows are on screen or where they sit.
const QUIET: [&str; 8] = [
    "activewindow",
    "windowtitle",
    "activelayout",
    "openlayer",
    "closelayer",
    "submap",
    "urgent",
    "bell",
];

/// What the windows on one output's visible workspaces hide of it.
#[derive(Debug, PartialEq)]
pub struct Cover {
    /// The share of the output under windows, from 0 to 1.
    pub share: f64,
    /// Whether any of those windows floats, and so can change size unannounced.
    pub floating: bool,
}

/// Reads Hyprland's `j/monitors` and `j/clients` replies. Without a matching
/// output it uses the first one.
pub fn coverage(monitors: &str, clients: &str, output: Option<&str>) -> Option<Cover> {
    let monitors: Value = serde_json::from_str(monitors).ok()?;
    let clients: Value = serde_json::from_str(clients).ok()?;
    let monitors = monitors.as_array()?;
    let monitor = monitors
        .iter()
        .find(|monitor| output.is_some() && monitor["name"].as_str() == output)
        .or_else(|| monitors.first())?;

    // Window positions use layout units, which are pixels divided by the scale.
    let scale = monitor["scale"].as_f64().filter(|scale| *scale > 0.0)?;
    let (mut width, mut height) = (
        monitor["width"].as_f64()? / scale,
        monitor["height"].as_f64()? / scale,
    );
    if monitor["transform"]
        .as_i64()
        .is_some_and(|turn| turn % 2 == 1)
    {
        (width, height) = (height, width);
    }
    let (left, top) = (monitor["x"].as_f64()?, monitor["y"].as_f64()?);
    let shown = |client: &Value| {
        let workspace = client["workspace"]["id"].as_i64();
        workspace.is_some()
            && ["activeWorkspace", "specialWorkspace"]
                .iter()
                .any(|kind| monitor[kind]["id"].as_i64() == workspace)
    };

    let (mut area, mut floating) = (0.0, false);
    for client in clients.as_array()? {
        if client["mapped"] != true || client["hidden"] == true || !shown(client) {
            continue;
        }
        let (x, y) = (client["at"][0].as_f64()?, client["at"][1].as_f64()?);
        let (w, h) = (client["size"][0].as_f64()?, client["size"][1].as_f64()?);
        let across = (x + w).min(left + width) - x.max(left);
        let down = (y + h).min(top + height) - y.max(top);
        if across > 0.0 && down > 0.0 {
            area += across * down;
        }
        floating |= client["floating"] == true;
    }
    let share = (area / (width * height)).min(1.0);
    Some(Cover { share, floating })
}

/// Events after which the workspaces may differ.
const PLACES: [&str; 8] = [
    "workspace",
    "createworkspace",
    "destroyworkspace",
    "moveworkspace",
    "focusedmon",
    "openwindow",
    "closewindow",
    "movewindow",
];

/// Events that mean a monitor came, went or was set anew by the config.
const OUTPUTS: [&str; 3] = ["monitoradded", "monitorremoved", "configreloaded"];

/// Events after which a window docked in the sidebar may be out of place.
const WINDOWS: [&str; 9] = [
    "openwindow",
    "closewindow",
    "movewindow",
    "changefloatingmode",
    "pin",
    "workspace",
    "focusedmon",
    "monitoradded",
    "configreloaded",
];

/// Reads Hyprland's `j/workspaces` and `j/activeworkspace` replies into
/// `[{ id, windows, showing }]` in order, without its hidden workspaces.
pub fn places(workspaces: &str, showing: &str) -> Option<Value> {
    let workspaces: Value = serde_json::from_str(workspaces).ok()?;
    let showing: Value = serde_json::from_str(showing).ok()?;
    let showing = showing["id"].as_i64()?;
    let mut places: Vec<(i64, i64)> = workspaces
        .as_array()?
        .iter()
        .filter_map(|place| Some((place["id"].as_i64()?, place["windows"].as_i64()?)))
        .filter(|(id, _)| *id > 0)
        .collect();
    places.sort();
    let place = |(id, windows): (i64, i64)| serde_json::json!({ "id": id, "windows": windows, "showing": id == showing });
    Some(places.into_iter().map(place).collect())
}

/// The workspaces now, or `None` without a Hyprland session.
pub fn workspaces() -> Option<Value> {
    places(&ask("j/workspaces").ok()?, &ask("j/activeworkspace").ok()?)
}

/// Brings a workspace to the screen.
pub fn show(workspace: u8) -> io::Result<()> {
    let reply = ask(&format!(
        "/dispatch hl.dsp.focus({{ workspace = {workspace} }})"
    ))?;
    match reply.trim() == "ok" {
        true => Ok(()),
        false => Err(io::Error::other(reply)),
    }
}

/// Whether the compositor holds the screen locked, or `None` if it does not say.
pub fn locked() -> Option<bool> {
    match ask("/locked").ok()?.trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Ends the session: the compositor leaves, and everything it shows with it.
pub fn leave() -> io::Result<()> {
    let reply = ask("/dispatch hl.dsp.exit()")?;
    // It may be gone before it answers.
    match reply.trim() {
        "ok" | "" => Ok(()),
        _ => Err(io::Error::other(reply)),
    }
}

/// Sample the logical pointer and suspend easing for this resize in
/// one compositor round trip. A busy compositor can skip a sample.
pub(crate) fn drawer_drag() -> Option<i32> {
    let reply = ask_within(
        "[[BATCH]]j/cursorpos;/eval if clbr_drawer_drag then clbr_drawer_drag() end",
        Duration::from_millis(4),
    )
    .ok()?;
    // The cursor object comes first, followed by the eval acknowledgement.
    let point = serde_json::Deserializer::from_str(&reply)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    i32::try_from(point["x"].as_i64()?).ok()
}

/// Hyprland's own list of monitors, as it gives it.
pub fn monitors() -> Option<String> {
    ask("j/monitors").ok()
}

/// The largest scale among the monitors that are on, from Hyprland's list
/// of them. A program that speaks X can be told one size only, whichever
/// monitor it opens on.
pub fn scale(monitors: &str) -> Option<f64> {
    let monitors: Value = serde_json::from_str(monitors).ok()?;
    let on = |monitor: &&Value| monitor["disabled"].as_bool() != Some(true);
    let scales = monitors.as_array()?.iter().filter(on);
    let scales = scales.filter_map(|monitor| monitor["scale"].as_f64());
    scales
        .filter(|scale| (0.5..=8.0).contains(scale))
        .reduce(f64::max)
}

/// The keyboard layout in use, as the two or three letters the system
/// calls it by, from Hyprland's list of devices: the main keyboard's, or
/// the first keyboard's when none is the main one.
pub fn layout(devices: &str) -> Option<String> {
    let devices: Value = serde_json::from_str(devices).ok()?;
    let keyboards = devices["keyboards"].as_array()?;
    let main = keyboards.iter().find(|keyboard| keyboard["main"] == true);
    let keyboard = main.or_else(|| keyboards.first())?;
    let index = keyboard["active_layout_index"].as_u64().unwrap_or(0) as usize;
    let layouts = keyboard["layout"].as_str()?;
    let code = layouts
        .split(',')
        .nth(index)
        .or(layouts.split(',').next())?;
    let code = code.trim();
    let plain =
        !code.is_empty() && code.len() <= 8 && code.bytes().all(|b| b.is_ascii_alphanumeric());
    plain.then(|| code.to_uppercase())
}

/// The keyboard layout in use now.
pub fn layout_now() -> Option<String> {
    layout(&ask("j/devices").ok()?)
}

/// Hyprland's own list of keyboard shortcuts, as it gives it.
pub fn binds() -> Option<String> {
    ask("j/binds").ok()
}

/// Runs a line of Hyprland's configuration now, as `hyprctl eval` does.
pub fn eval(code: &str) -> io::Result<()> {
    // A monitor changing its mode can keep the compositor a moment.
    let reply = ask_within(&format!("/eval {code}"), Duration::from_secs(3))?;
    match reply.trim() == "ok" {
        true => Ok(()),
        false => Err(io::Error::other(reply)),
    }
}

/// Calls `changed` whenever the workspaces may have changed.
pub fn follow(changed: impl Fn() + 'static) {
    listen(&PLACES, changed);
}

/// Calls `changed` whenever a monitor comes or goes, until what it returns
/// is stopped.
pub fn follow_monitors(changed: impl Fn() + 'static) -> Option<glib::JoinHandle<()>> {
    listen(&OUTPUTS, changed)
}

/// Calls `changed` whenever a window comes, goes or changes how it is held,
/// until what it returns is stopped.
pub fn follow_windows(changed: impl Fn() + 'static) -> Option<glib::JoinHandle<()>> {
    listen(&WINDOWS, changed)
}

/// Hyprland's own list of windows, as it gives it.
pub fn clients() -> Option<String> {
    ask("j/clients").ok()
}

/// Hyprland's own list of layers, as it gives it.
pub fn layers() -> Option<String> {
    ask("j/layers").ok()
}

/// The number of the workspace on screen.
pub fn showing() -> Option<i64> {
    let reply: Value = serde_json::from_str(&ask("j/activeworkspace").ok()?).ok()?;
    reply["id"].as_i64().filter(|id| *id > 0)
}

/// Runs several calls on windows in one round trip, in order. Each is one
/// of Hyprland's own, written by the desktop: no page gives a word of it.
pub fn dispatch(calls: &[String]) -> io::Result<()> {
    if calls.is_empty() {
        return Ok(());
    }
    let batch: Vec<String> = calls
        .iter()
        .map(|call| format!("/dispatch {call}"))
        .collect();
    let reply = ask(&format!("[[BATCH]]{}", batch.join(";")))?;
    match reply.split_whitespace().all(|word| word == "ok") {
        true => Ok(()),
        false => Err(io::Error::other(reply)),
    }
}

/// Calls `changed` after any of the events named.
fn listen(
    names: &'static [&'static str],
    changed: impl Fn() + 'static,
) -> Option<glib::JoinHandle<()>> {
    let Some(events) = socket(".socket2.sock") else {
        eprintln!("No Hyprland session found. Not watching it.");
        return None;
    };
    Some(glib::spawn_future_local(async move {
        let address = gio::UnixSocketAddress::new(&events);
        let connection = match gio::SocketClient::new().connect_future(&address).await {
            Ok(connection) => connection,
            Err(err) => return eprintln!("Not watching Hyprland: {err}"),
        };
        let lines = gio::DataInputStream::new(&connection.input_stream());
        // A burst of events, as when a workspace empties, is one change.
        let changed = surface::settle(Duration::from_millis(30), changed);
        while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
            let name = line.split('>').next().unwrap_or_default();
            if names
                .iter()
                .any(|each| name.trim_end_matches("v2") == *each)
            {
                changed();
            }
        }
    }))
}

/// Finds a socket of the Hyprland instance that owns this Wayland display.
/// The display decides, because the name Hyprland leaves in the environment
/// can be another instance's: a desktop running in a window of an outer
/// Hyprland is started by services that carry the outer one's name.
/// The process behind each window that is on a workspace, from Hyprland's
/// `j/clients` reply.
pub fn owners(clients: &str) -> Option<Vec<u32>> {
    let clients: Value = serde_json::from_str(clients).ok()?;
    let owner = |client: &Value| {
        let mapped = client
            .get("mapped")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let pid = u32::try_from(client.get("pid")?.as_i64()?).ok()?;
        (mapped && pid > 0).then_some(pid)
    };
    Some(clients.as_array()?.iter().filter_map(owner).collect())
}

/// Whether a panel of another process than `ours` shows over everything,
/// from Hyprland's `j/layers` reply. Such a panel holds the keyboard.
pub fn held(layers: &str, ours: u32) -> Option<bool> {
    let layers: Value = serde_json::from_str(layers).ok()?;
    let over = |monitor: &Value| {
        let top = monitor.get("levels")?.get("3")?.as_array()?;
        Some(top.iter().any(|layer| {
            let panel = layer.get("namespace").and_then(Value::as_str) == Some("clbr-panel");
            panel && layer.get("pid").and_then(Value::as_u64) != Some(u64::from(ours))
        }))
    };
    Some(
        layers
            .as_object()?
            .values()
            .filter_map(over)
            .any(|held| held),
    )
}

/// Whether a panel of another process holds the keyboard now.
pub fn panel_holds(ours: u32) -> bool {
    let layers = ask("j/layers").ok();
    layers
        .and_then(|layers| held(&layers, ours))
        .unwrap_or(false)
}

/// The process behind each window now.
pub fn windows() -> Option<Vec<u32>> {
    owners(&ask("j/clients").ok()?)
}

/// What Hyprland announces, a line for each thing that happens, for a
/// program that waits on it without a main loop.
pub fn events() -> io::Result<UnixStream> {
    let path = socket(".socket2.sock").ok_or(io::ErrorKind::NotFound)?;
    UnixStream::connect(path)
}

fn socket(name: &str) -> Option<PathBuf> {
    let dir = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("hypr");
    let shown = env::var("WAYLAND_DISPLAY").ok().and_then(|display| {
        fs::read_dir(&dir)
            .ok()?
            .flatten()
            .find(|entry| {
                fs::read_to_string(entry.path().join("hyprland.lock"))
                    .is_ok_and(|lock| lock.lines().nth(1) == Some(display.as_str()))
            })?
            .file_name()
            .into_string()
            .ok()
    });
    let named = || env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
    let instance = shown.or_else(named).filter(|name| !name.is_empty())?;
    Some(dir.join(instance).join(name))
}

fn ask(request: &str) -> io::Result<String> {
    ask_within(request, Duration::from_millis(500))
}

fn ask_within(request: &str, limit: Duration) -> io::Result<String> {
    let path = socket(".socket.sock").ok_or(io::ErrorKind::NotFound)?;
    let mut stream = UnixStream::connect(path)?;
    let limit = Some(limit);
    stream.set_read_timeout(limit)?;
    stream.set_write_timeout(limit)?;
    stream.write_all(request.as_bytes())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply)
}

/// Calls `changed` with the covered share of `output()` now and whenever the
/// windows on screen change. Hyprland announces windows opening, closing and
/// changing workspace, but not a floating window being dragged or resized, so
/// while one is showing this looks again every second.
pub fn watch(output: impl Fn() -> Option<String> + 'static, changed: impl Fn(f64) + 'static) {
    let Some(events) = socket(".socket2.sock") else {
        eprintln!("No Hyprland session found. Not watching windows.");
        return;
    };
    let measure = Rc::new(move || {
        let cover = ask("j/monitors")
            .and_then(|monitors| Ok((monitors, ask("j/clients")?)))
            .map(|(monitors, clients)| coverage(&monitors, &clients, output().as_deref()));
        match cover {
            Ok(Some(cover)) => {
                changed(cover.share);
                return cover.floating;
            }
            Ok(None) => eprintln!("Hyprland sent a reply this version cannot read."),
            Err(err) => eprintln!("Could not ask Hyprland about windows: {err}"),
        }
        false
    });
    let looking = RefCell::new(None::<glib::SourceId>);
    let check = move || {
        let floating = measure();
        let mut looking = looking.borrow_mut();
        if floating && looking.is_none() {
            let measure = measure.clone();
            *looking = Some(glib::timeout_add_local(AGAIN, move || {
                measure();
                glib::ControlFlow::Continue
            }));
        } else if !floating && let Some(timer) = looking.take() {
            timer.remove();
        }
    };
    glib::spawn_future_local(async move {
        let address = gio::UnixSocketAddress::new(&events);
        let connection = match gio::SocketClient::new().connect_future(&address).await {
            Ok(connection) => connection,
            Err(err) => return eprintln!("Not watching windows: {err}"),
        };
        let lines = gio::DataInputStream::new(&connection.input_stream());
        check();
        let check = surface::settle(Duration::from_millis(100), check);
        while let Ok(Some(line)) = lines.read_line_utf8_future(glib::Priority::DEFAULT).await {
            if !QUIET.iter().any(|name| line.starts_with(name)) {
                check();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{coverage, held, layout, owners, scale};

    #[test]
    fn reads_the_layout_of_the_main_keyboard() {
        let devices = r#"{"mice": [], "keyboards": [
            {"name": "power-button", "layout": "us", "active_layout_index": 0, "main": false},
            {"name": "keys", "layout": "us,de", "active_layout_index": 1, "active_keymap": "German", "main": true}
        ]}"#;
        assert_eq!(layout(devices).as_deref(), Some("DE"));
        // With no main keyboard the first one says, and a number past the list is the first layout.
        let first = r#"{"keyboards": [{"layout": "us, fr", "active_layout_index": 7}]}"#;
        assert_eq!(layout(first).as_deref(), Some("US"));
        for none in [
            r#"{"keyboards": []}"#,
            r#"{"keyboards": [{"layout": "<b>"}]}"#,
            "not json",
        ] {
            assert_eq!(layout(none), None, "{none}");
        }
    }

    #[test]
    fn tells_a_panel_of_another_process_that_shows_over_everything() {
        let layers = |level: &str, pid: u32| {
            format!(
                r#"{{"HDMI-A-1": {{"levels": {{"0": [], "2": [{{"namespace": "clbr-bar", "pid": 5}}],
                "{level}": [{{"namespace": "clbr-panel", "pid": {pid}, "x": 500, "y": 404}}]}}}}}}"#
            )
        };
        assert_eq!(held(&layers("3", 7), 9), Some(true));
        // Its own popup does not count, nor a panel that lies under everything.
        assert_eq!(held(&layers("3", 9), 9), Some(false));
        assert_eq!(held(&layers("0", 7), 9), Some(false));
        assert_eq!(held("not json", 9), None);
    }

    #[test]
    fn reads_the_process_behind_each_window() {
        let clients = r#"[
            {"class": "steam", "pid": 163124, "mapped": true, "xwayland": true},
            {"class": "hidden", "pid": 77, "mapped": false},
            {"class": "old", "pid": 12},
            {"class": "none", "pid": -1, "mapped": true},
            {"class": "nameless"}
        ]"#;
        assert_eq!(owners(clients), Some(vec![163124, 12]));
        assert_eq!(owners("[]"), Some(vec![]));
        assert_eq!(owners("{}"), None);
        assert_eq!(owners("not json"), None);
    }

    #[test]
    fn the_largest_scale_of_a_monitor_that_is_on() {
        assert_eq!(scale(SCREEN), Some(1.0));
        let two = r#"[{"name":"A","scale":1.5,"disabled":false},{"name":"B","scale":1.25},
            {"name":"C","scale":2,"disabled":true},{"name":"D","scale":90},{"name":"E"}]"#;
        assert_eq!(scale(two), Some(1.5));
        assert_eq!(scale("[]"), None);
        assert_eq!(scale("not json"), None);
    }

    const SCREEN: &str = r#"[{"name":"DP-1","x":0,"y":0,"width":3840,"height":2160,"scale":1,
        "transform":0,"activeWorkspace":{"id":2,"name":"2"},
        "specialWorkspace":{"address":"","type":"","name":""}}]"#;

    fn window(at: [i32; 2], size: [i32; 2], workspace: i32) -> String {
        format!(
            r#"{{"at":{at:?},"size":{size:?},"workspace":{{"id":{workspace}}},"mapped":true,
            "hidden":false,"floating":false}}"#
        )
    }

    fn cover(screen: &str, windows: &[String]) -> super::Cover {
        coverage(screen, &format!("[{}]", windows.join(",")), Some("DP-1")).unwrap()
    }

    fn share(screen: &str, windows: &[String]) -> f64 {
        cover(screen, windows).share
    }

    #[test]
    fn only_a_showing_floating_window_asks_for_another_look() {
        let floats = |workspace| window([0, 0], [900, 700], workspace).replace("false}", "true}");
        assert!(cover(SCREEN, &[floats(2)]).floating);
        assert!(!cover(SCREEN, &[floats(3), window([23, 23], [3794, 2114], 2)]).floating);
    }

    #[test]
    fn an_empty_workspace_is_uncovered() {
        assert_eq!(share(SCREEN, &[]), 0.0);
        // Windows on a workspace that is not showing do not count.
        assert_eq!(share(SCREEN, &[window([23, 23], [3794, 2114], 3)]), 0.0);
    }

    #[test]
    fn tiles_cover_the_screen_apart_from_gaps() {
        let pair = [
            window([23, 23], [1886, 2114], 2),
            window([1931, 23], [1886, 2114], 2),
        ];
        assert!(share(SCREEN, &pair) > 0.9);
    }

    #[test]
    fn a_small_floating_window_leaves_the_screen_open() {
        assert!(share(SCREEN, &[window([1445, 550], [950, 1060], 2)]) < 0.2);
        // Only the part of a window that is on the screen counts.
        assert!(share(SCREEN, &[window([3740, 0], [950, 2160], 2)]) < 0.03);
    }

    #[test]
    fn scale_and_rotation_set_the_screen_size() {
        let screen = SCREEN
            .replace(r#""scale":1"#, r#""scale":2"#)
            .replace(r#""transform":0"#, r#""transform":1"#);
        // A 4K screen at scale 2, turned on its side, is 1080 by 1920.
        assert_eq!(share(&screen, &[window([0, 0], [1080, 960], 2)]), 0.5);
    }

    #[test]
    fn an_open_special_workspace_counts() {
        let screen = SCREEN.replace(
            r#"{"address":"","type":"","name":""}"#,
            r#"{"id":-98,"name":"special:magic"}"#,
        );
        assert!(share(&screen, &[window([0, 0], [3840, 2160], -98)]) > 0.99);
        assert_eq!(share(SCREEN, &[window([0, 0], [3840, 2160], -98)]), 0.0);
    }

    #[test]
    fn lists_workspaces_in_order_with_the_one_showing() {
        let all = r#"[{"id":3,"windows":1},{"id":-98,"windows":1},{"id":1,"windows":2}]"#;
        let expected = serde_json::json!([
            { "id": 1, "windows": 2, "showing": false },
            { "id": 3, "windows": 1, "showing": true },
        ]);
        assert_eq!(super::places(all, r#"{"id":3}"#), Some(expected));
        assert_eq!(super::places("unknown request", r#"{"id":3}"#), None);
    }

    #[test]
    fn unreadable_replies_give_no_answer() {
        assert_eq!(coverage("unknown request", "[]", None), None);
        assert_eq!(coverage("[]", "[]", None), None);
    }
}
