//! Programs shown in the sidebar. A program is not a page, so the sidebar
//! cannot draw it. The compositor draws the program's own window in the
//! gap the sidebar leaves under its tabs: floating, on every workspace,
//! with no border. While its tab is not showing, the window waits on a
//! workspace nobody sees and the program goes on running.
//!
//! Only a window of a program the person put in the sidebar is ever moved,
//! and it is found by the service the desktop started that program in. A
//! window is taken the first time its tab shows. Until then it is a tile
//! like any other.
//!
//! A website or a terminal command shown as an app is held the same way.
//! Its window is drawn by the desktop's own program, in a service named
//! for the app.
use crate::programs;
use serde_json::Value;
use std::{fs, io, path::Path};

/// The workspace nobody sees.
pub const AWAY: &str = "special:clbr-dock";
/// How many programs the sidebar holds at most.
pub const MOST: usize = 8;
/// The least distance from the sidebar's left edge to a docked window.
/// Hyprland lets a floating window be resized from 15 pixels outside it.
/// Nearer than that, a drag in the gap beside the sidebar would take hold
/// of the docked window and not of the tile it belongs to.
pub const CLEAR: i32 = 16;
/// A gap smaller than this holds no window.
const LEAST: i32 = 80;
/// More than the page may keep at the gap's right: a window this far past
/// the gap's right edge is past the sidebar's own.
const PAST: i32 = 512;

/// A place on the screen, in the compositor's own points.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// A window as Hyprland lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub address: String,
    pub pid: u32,
    pub floating: bool,
    pub pinned: bool,
    pub workspace: String,
    pub at: Rect,
}

/// Whether this is how Hyprland writes a window's address. It goes into a
/// call the compositor runs, so nothing else is let through.
fn address(text: &str) -> bool {
    text.strip_prefix("0x").is_some_and(|hex| {
        (1..=16).contains(&hex.len())
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// Every window that shows, from Hyprland's `j/clients` reply.
pub fn windows(clients: &str) -> Vec<Window> {
    let clients: Value = serde_json::from_str(clients).unwrap_or_default();
    let number = |value: &Value| value.as_i64().and_then(|n| i32::try_from(n).ok());
    let window = |client: &Value| {
        let name = client["address"].as_str().filter(|text| address(text))?;
        let (at, size) = (&client["at"], &client["size"]);
        if !client["mapped"].as_bool().unwrap_or(true) {
            return None;
        }
        Some(Window {
            address: name.to_owned(),
            pid: u32::try_from(client["pid"].as_i64()?)
                .ok()
                .filter(|pid| *pid > 0)?,
            floating: client["floating"].as_bool()?,
            pinned: client["pinned"].as_bool()?,
            workspace: client["workspace"]["name"].as_str()?.to_owned(),
            at: Rect {
                x: number(&at[0])?,
                y: number(&at[1])?,
                w: number(&size[0])?,
                h: number(&size[1])?,
            },
        })
    };
    clients
        .as_array()
        .map(|all| all.iter().filter_map(window).collect())
        .unwrap_or_default()
}

/// The service a process runs in, if the desktop started it there: a
/// program's, or an app's. Read from what the kernel says of the process.
pub fn start(cgroup: &str) -> Option<&str> {
    let path = cgroup.lines().find_map(|line| line.strip_prefix("0::"))?;
    let unit = path.trim_end().rsplit('/').next()?;
    let ours = unit.starts_with("clbr-program-") || unit.starts_with("clbr-app-");
    (ours && unit.ends_with(".service")).then_some(unit)
}

/// Whether a service is a start of this program, by its name. A name
/// without a program's ending is an app's, whose service is named for it
/// and the number of the process that started it.
pub fn of(unit: &str, id: &str) -> bool {
    if !id.ends_with(programs::ENDING) {
        let started = unit
            .strip_suffix(".service")
            .and_then(|name| name.strip_prefix("clbr-app-"))
            .and_then(|rest| rest.strip_prefix(id))
            .and_then(|rest| rest.strip_prefix('-'));
        return crate::app::valid(id)
            && started.is_some_and(|by| !by.is_empty() && by.bytes().all(|b| b.is_ascii_digit()));
    }
    let head = unit
        .strip_suffix(".service")
        .and_then(|name| name.rsplit_once('-'))
        .map(|(head, _)| head.to_owned());
    crate::running::valid(unit)
        && head.is_some()
        && head.as_deref() == programs::unit(id, 0).strip_suffix("-0")
}

/// Whether the sidebar holds this window already: it waits out of sight,
/// or it is laid over the sidebar now.
pub fn held(window: &Window) -> bool {
    window.workspace == AWAY || (window.pinned && window.floating)
}

/// The window of a program that belongs in its tab: the one the sidebar
/// holds already, or else the first the program opened. `start` names the
/// service a process runs in.
pub fn choose<'a>(
    windows: &'a [Window],
    id: &str,
    start: impl Fn(u32) -> Option<String>,
) -> Option<&'a Window> {
    let mut theirs = windows
        .iter()
        .filter(|window| start(window.pid).is_some_and(|unit| of(&unit, id)))
        .peekable();
    let first = theirs.peek().copied();
    theirs.find(|window| held(window)).or(first)
}

/// The gap under the tabs, on the screen: the sidebar's own place from
/// Hyprland's `j/layers` reply, less what the page keeps on each side, as
/// `[top, right, bottom, left]`. `wide` is the sidebar's width as the
/// sidebar itself knows it: while its edge is dragged, Hyprland's answer is
/// a step behind, and the right edge stays where it is. Nothing while the
/// sidebar is not shown, or when the gap is too small to hold a window.
pub fn gap(layers: &str, ours: u32, keeps: [i32; 4], wide: Option<i32>) -> Option<Rect> {
    let layers: Value = serde_json::from_str(layers).ok()?;
    let sidebar = layers.as_object()?.values().find_map(|monitor| {
        monitor["levels"]
            .as_object()?
            .values()
            .flat_map(|level| level.as_array().into_iter().flatten())
            .find(|layer| {
                layer["namespace"] == "clbr-drawer" && layer["pid"].as_u64() == Some(ours.into())
            })
    })?;
    let side = |name: &str| sidebar[name].as_i64().and_then(|n| i32::try_from(n).ok());
    let [top, right, bottom, left] = keeps.map(|kept| kept.clamp(0, 512));
    let left = left.max(CLEAR);
    let end = side("x")? + side("w")?;
    let wide = wide.filter(|wide| *wide > 0).unwrap_or(side("w")?);
    let gap = Rect {
        x: end - wide + left,
        y: side("y")? + top,
        w: wide - left - right,
        h: side("h")? - top - bottom,
    };
    (gap.w >= LEAST && gap.h >= LEAST).then_some(gap)
}

fn on(window: &Window, rest: &str) -> String {
    format!("{{ {rest}window = \"address:{}\" }}", window.address)
}

fn prop(window: &Window, name: &str, value: &str) -> String {
    let rest = format!("prop = \"{name}\", value = {value}, ");
    format!("hl.dsp.window.set_prop({})", on(window, &rest))
}

fn float(window: &Window, action: &str) -> String {
    // Whatever the action says, Hyprland 0.57.2 turns floating over, as it
    // does pinning. So this too is sent only to a window that is the other
    // way now.
    let rest = format!("action = \"{action}\", ");
    format!("hl.dsp.window.float({})", on(window, &rest))
}

fn pin(window: &Window) -> String {
    // Hyprland's call turns pinning over, so it is sent only to a window
    // that is the other way now.
    format!("hl.dsp.window.pin({})", on(window, ""))
}

fn carry(window: &Window, workspace: &str) -> String {
    let rest = format!("workspace = {workspace}, follow = false, ");
    format!("hl.dsp.window.move({})", on(window, &rest))
}

/// What to ask of Hyprland so that a window lies in the gap. Nothing is
/// asked for what is so already. `plain` says the window has its border
/// off already. It is sized and moved while still out of sight, and shown after.
pub fn place(window: &Window, gap: Rect, showing: i64, plain: bool) -> Vec<String> {
    let mut calls = Vec::new();
    if !window.floating {
        calls.push(float(window, "set"));
    }
    if !plain {
        calls.push(prop(window, "border_size", "0"));
        calls.push(prop(window, "rounding", "0"));
        calls.push(prop(window, "no_shadow", "1"));
        calls.push(prop(window, "no_anim", "1"));
    }
    if window.at != gap || !window.floating {
        let size = format!("x = {}, y = {}, ", gap.w, gap.h);
        calls.push(format!("hl.dsp.window.resize({})", on(window, &size)));
        let point = format!("x = {}, y = {}, ", gap.x, gap.y);
        calls.push(format!("hl.dsp.window.move({})", on(window, &point)));
    }
    if window.workspace == AWAY {
        calls.push(carry(window, &showing.to_string()));
    }
    if !window.pinned {
        calls.push(pin(window));
    }
    calls
}

/// What to ask so that a window in the gap waits out of sight while the
/// sidebar's edge is dragged. It keeps its size and its workspace: a
/// window carried away while a button is down ends the drag. It goes
/// past the sidebar's right edge, which is the screen's. Under the
/// sidebar it would show at that edge, where the page is a step behind
/// the sidebar's new width and has drawn nothing yet.
pub fn park(window: &Window, gap: Rect) -> Vec<String> {
    let x = gap.x + gap.w + PAST;
    if window.at.x == x {
        return Vec::new();
    }
    let point = format!("x = {x}, y = {}, ", window.at.y);
    vec![format!("hl.dsp.window.move({})", on(window, &point))]
}

/// What to ask so that a window waits out of sight.
pub fn hide(window: &Window) -> Vec<String> {
    let mut calls = Vec::new();
    // A window on every workspace cannot be carried to one.
    if window.pinned {
        calls.push(pin(window));
    }
    if window.workspace != AWAY {
        calls.push(carry(window, &format!("\"{AWAY}\"")));
    }
    calls
}

/// What to ask so that a window is a tile on the screen again, with its
/// border back. Left floating it would lie under the sidebar, out of sight.
pub fn release(window: &Window, showing: i64) -> Vec<String> {
    let mut calls = Vec::new();
    if window.pinned {
        calls.push(pin(window));
    }
    if window.workspace == AWAY {
        calls.push(carry(window, &showing.to_string()));
    }
    for name in ["border_size", "rounding", "no_shadow", "no_anim"] {
        calls.push(prop(window, name, "\"unset\""));
    }
    if window.floating {
        calls.push(float(window, "unset"));
    }
    calls
}

/// The programs the person put in the sidebar, in their order, from the
/// file that keeps them: one name to a line.
pub fn kept(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut all: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim) {
        // A program's name, or an app's. Which apps may be held is asked
        // where the list is used.
        let named = programs::named(line) || (line.len() <= 200 && crate::app::valid(line));
        if named && !all.iter().any(|each| each == line) && all.len() < MOST {
            all.push(line.to_owned());
        }
    }
    all
}

/// Keeps the list, whole or not at all.
pub fn keep(path: &Path, all: &[String]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let fresh = path.with_extension("new");
    fs::write(
        &fresh,
        all.iter().map(|id| format!("{id}\n")).collect::<String>(),
    )?;
    fs::rename(fresh, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(address: &str, pid: u32) -> Window {
        Window {
            address: address.into(),
            pid,
            floating: false,
            pinned: false,
            workspace: "2".into(),
            at: Rect {
                x: 10,
                y: 58,
                w: 900,
                h: 700,
            },
        }
    }

    const GAP: Rect = Rect {
        x: 1870,
        y: 120,
        w: 674,
        h: 1300,
    };

    #[test]
    fn only_an_address_as_hyprland_writes_it_is_let_through() {
        assert!(address("0x5578a849a6e0"));
        for bad in [
            "",
            "0x",
            "5578a849a6e0",
            "0X5578",
            "0x5578A8",
            "0x12\" }) os.exit() --",
            "0x12345678901234567",
        ] {
            assert!(!address(bad), "{bad}");
        }
    }

    #[test]
    fn windows_are_read_from_hyprlands_list() {
        let clients = r#"[
            {"address":"0x1a","mapped":true,"pid":40,"floating":false,"pinned":false,
             "workspace":{"id":2,"name":"2"},"at":[10,58],"size":[900,700]},
            {"address":"0x2b","mapped":true,"pid":41,"floating":true,"pinned":false,
             "workspace":{"id":-98,"name":"special:clbr-dock"},"at":[1870,120],"size":[674,1300]},
            {"address":"0x3c","mapped":false,"pid":42,"floating":false,"pinned":false,
             "workspace":{"id":2,"name":"2"},"at":[0,0],"size":[1,1]},
            {"address":"0x4d\"","mapped":true,"pid":43,"floating":false,"pinned":false,
             "workspace":{"id":2,"name":"2"},"at":[0,0],"size":[1,1]},
            {"address":"0x5e","mapped":true,"pid":0,"floating":false,"pinned":false,
             "workspace":{"id":2,"name":"2"},"at":[0,0],"size":[1,1]}
        ]"#;
        let all = windows(clients);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0], window("0x1a", 40));
        assert_eq!(all[1].workspace, AWAY);
        assert_eq!(all[1].at, GAP);
        assert!(windows("").is_empty());
        assert!(windows("{}").is_empty());
    }

    #[test]
    fn a_start_is_matched_to_its_program_by_name() {
        assert!(of(
            "clbr-program-slack-1798565286000.service",
            "slack.desktop"
        ));
        assert!(of(
            "clbr-program-org-gnome-nautilus-1798565286000.service",
            "org.gnome.Nautilus.desktop"
        ));
        assert!(!of(
            "clbr-program-slack-1798565286000.service",
            "vlc.desktop"
        ));
        assert!(!of(
            "clbr-program-slack-beta-1798565286000.service",
            "slack.desktop"
        ));
        assert!(!of("clbr-app-slack-17.service", "slack.desktop"));
        assert!(!of("slack.service", "slack.desktop"));
    }

    #[test]
    fn a_start_is_matched_to_its_app_by_name() {
        assert!(of("clbr-app-gmail-143287.service", "gmail"));
        // Another app whose name begins the same, a part of the app that
        // is not its window, and a program of that name are not it.
        assert!(!of("clbr-app-gmail-two-143287.service", "gmail"));
        assert!(!of("clbr-app-gmail-popup-143287.service", "gmail"));
        assert!(!of("clbr-app-gmail-.service", "gmail"));
        assert!(!of("clbr-app-gmail-143287", "gmail"));
        assert!(!of("clbr-program-gmail-1798565286000.service", "gmail"));
        assert!(!of("clbr-app-gmail-143287.service", "Gmail"));
        assert!(!of("clbr-app--1.service", ""));
        let group = |unit: &str| {
            format!("0::/user.slice/user-1000.slice/user@1000.service/app.slice/{unit}\n")
        };
        assert_eq!(
            start(&group("clbr-app-gmail-17.service")),
            Some("clbr-app-gmail-17.service")
        );
        assert_eq!(
            start(&group("clbr-program-slack-1798565286000.service")),
            Some("clbr-program-slack-1798565286000.service")
        );
        assert_eq!(start(&group("app-ghostty-12.scope")), None);
        assert_eq!(start(&group("clbr-net-drawer-12.service")), None);
        assert_eq!(start(""), None);
    }

    #[test]
    fn the_window_held_already_is_chosen_before_the_first() {
        let start = |pid: u32| match pid {
            40 | 41 => Some("clbr-program-slack-1.service".to_owned()),
            50 => Some("clbr-program-vlc-2.service".to_owned()),
            _ => None,
        };
        let mut all = vec![window("0x1a", 50), window("0x2b", 40), window("0x3c", 41)];
        let chosen = |all: &[Window], id: &str| choose(all, id, start).map(|w| w.address.clone());
        assert_eq!(chosen(&all, "slack.desktop").as_deref(), Some("0x2b"));
        assert_eq!(chosen(&all, "vlc.desktop").as_deref(), Some("0x1a"));
        assert_eq!(chosen(&all, "code.desktop"), None);
        all[2].workspace = AWAY.into();
        assert_eq!(chosen(&all, "slack.desktop").as_deref(), Some("0x3c"));
        all[2].workspace = "2".into();
        all[2].floating = true;
        assert!(!held(&all[2]));
        all[2].pinned = true;
        assert_eq!(chosen(&all, "slack.desktop").as_deref(), Some("0x3c"));
    }

    #[test]
    fn the_gap_is_the_sidebar_less_what_the_page_keeps() {
        let layers = r#"{"DP-1":{"levels":{
            "0":[{"namespace":"wallpaper","pid":7,"x":0,"y":0,"w":2560,"h":1440}],
            "2":[{"namespace":"clbr-bar","pid":8,"x":0,"y":0,"w":2560,"h":48},
                 {"namespace":"clbr-drawer","pid":9,"x":1854,"y":48,"w":706,"h":1392}],
            "3":[]}}}"#;
        assert_eq!(gap(layers, 9, [72, 16, 20, 16], None), Some(GAP));
        assert_eq!(gap(layers, 9, [72, 16, 20, 16], Some(706)), Some(GAP));
        // Never nearer the left edge than a drag on a window's border reaches.
        let near = gap(layers, 9, [72, 16, 20, 0], None).unwrap();
        assert_eq!((near.x, near.w), (1854 + CLEAR, 706 - CLEAR - 16));
        // Dragged wider: the right edge holds and the left one moves out.
        let wider = gap(layers, 9, [72, 16, 20, 16], Some(906)).unwrap();
        assert_eq!(
            (wider.x, wider.w, wider.x + wider.w),
            (1670, 874, GAP.x + GAP.w)
        );
        assert_eq!(gap(layers, 10, [72, 16, 20, 16], None), None);
        assert_eq!(gap(layers, 9, [72, 400, 20, 300], None), None);
        assert_eq!(gap("", 9, [0; 4], None), None);
    }

    #[test]
    fn a_tile_is_floated_made_plain_sized_and_then_pinned() {
        let calls = place(&window("0x1a", 40), GAP, 2, false);
        assert_eq!(
            calls,
            [
                r#"hl.dsp.window.float({ action = "set", window = "address:0x1a" })"#,
                r#"hl.dsp.window.set_prop({ prop = "border_size", value = 0, window = "address:0x1a" })"#,
                r#"hl.dsp.window.set_prop({ prop = "rounding", value = 0, window = "address:0x1a" })"#,
                r#"hl.dsp.window.set_prop({ prop = "no_shadow", value = 1, window = "address:0x1a" })"#,
                r#"hl.dsp.window.set_prop({ prop = "no_anim", value = 1, window = "address:0x1a" })"#,
                r#"hl.dsp.window.resize({ x = 674, y = 1300, window = "address:0x1a" })"#,
                r#"hl.dsp.window.move({ x = 1870, y = 120, window = "address:0x1a" })"#,
                r#"hl.dsp.window.pin({ window = "address:0x1a" })"#,
            ]
        );
        // No call holds a size limit: clearing one crashed Hyprland 0.57.2.
        assert!(
            calls
                .iter()
                .all(|call| !call.contains("_size\", value = \""))
        );
    }

    #[test]
    fn a_waiting_window_is_shown_and_one_in_place_is_left_alone() {
        let mut waiting = window("0x2b", 41);
        waiting.floating = true;
        waiting.workspace = AWAY.into();
        waiting.at = GAP;
        assert_eq!(
            place(&waiting, GAP, 3, true),
            [
                r#"hl.dsp.window.move({ workspace = 3, follow = false, window = "address:0x2b" })"#,
                r#"hl.dsp.window.pin({ window = "address:0x2b" })"#,
            ]
        );
        let mut there = waiting.clone();
        there.workspace = "3".into();
        there.pinned = true;
        assert!(place(&there, GAP, 3, true).is_empty());
        // Only the pinned one is unpinned: the call turns pinning over.
        assert_eq!(
            hide(&there),
            [
                r#"hl.dsp.window.pin({ window = "address:0x2b" })"#,
                r#"hl.dsp.window.move({ workspace = "special:clbr-dock", follow = false, window = "address:0x2b" })"#,
            ]
        );
        assert!(hide(&waiting).is_empty());
        let wider = Rect { w: 900, ..GAP };
        assert_eq!(place(&there, wider, 3, true).len(), 2);
    }

    #[test]
    fn a_window_is_parked_by_a_move_alone_and_put_back_after() {
        let mut there = window("0x2b", 41);
        (there.floating, there.pinned, there.at) = (true, true, GAP);
        assert_eq!(
            park(&there, GAP),
            [r#"hl.dsp.window.move({ x = 3056, y = 120, window = "address:0x2b" })"#]
        );
        // Parked, it is left alone however the gap changes at its left.
        there.at.x = 3056;
        let narrower = Rect {
            x: GAP.x + 200,
            w: GAP.w - 200,
            ..GAP
        };
        assert!(park(&there, narrower).is_empty());
        // Let go, it takes the new gap in one step.
        assert_eq!(
            place(&there, narrower, 2, true),
            [
                r#"hl.dsp.window.resize({ x = 474, y = 1300, window = "address:0x2b" })"#,
                r#"hl.dsp.window.move({ x = 2070, y = 120, window = "address:0x2b" })"#,
            ]
        );
    }

    #[test]
    fn a_released_window_comes_back_with_its_border() {
        let mut waiting = window("0x2b", 41);
        waiting.floating = true;
        waiting.workspace = AWAY.into();
        let calls = release(&waiting, 1);
        assert_eq!(
            calls[0],
            r#"hl.dsp.window.move({ workspace = 1, follow = false, window = "address:0x2b" })"#
        );
        assert_eq!(calls.len(), 6);
        assert_eq!(
            calls[5],
            r#"hl.dsp.window.float({ action = "unset", window = "address:0x2b" })"#
        );
        // A tile is not turned into a floating window by the same call.
        waiting.floating = false;
        assert!(
            release(&waiting, 1)
                .iter()
                .all(|call| !call.contains("float"))
        );
        waiting.floating = true;
        assert!(
            calls[1..5]
                .iter()
                .all(|call| call.contains("value = \"unset\""))
        );
        assert!(
            calls
                .iter()
                .all(|call| !call.contains("max_size") && !call.contains("min_size"))
        );
    }

    #[test]
    fn the_list_keeps_only_names_once_and_not_too_many() {
        let dir = std::env::temp_dir().join(format!("clbr-dock-{}", std::process::id()));
        let path = dir.join("sidebar-programs");
        assert!(kept(&path).is_empty());
        keep(&path, &["slack.desktop".into(), "vlc.desktop".into()]).unwrap();
        assert_eq!(kept(&path), ["slack.desktop", "vlc.desktop"]);
        let many: String = (0..20).map(|n| format!("p{n}.desktop\n")).collect();
        fs::write(
            &path,
            format!(
                "slack.desktop\n../etc/passwd\nslack.desktop\n\nassistant\n /x.desktop\n{many}"
            ),
        )
        .unwrap();
        let all = kept(&path);
        assert_eq!(all.len(), MOST);
        // A program's name or an app's, and nothing that is neither.
        assert_eq!(all[0], "slack.desktop");
        assert_eq!(all[1], "assistant");
        assert_eq!(all[2], "p0.desktop");
        fs::remove_dir_all(dir).unwrap();
    }
}
