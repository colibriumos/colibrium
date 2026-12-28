//! The monitors and how they are set. Hyprland holds each monitor's mode,
//! scale and place, and takes new ones as a line of its configuration. A
//! monitor's own brightness is read and set over its cable with `ddcutil`.
//! The size of text is the person's desktop setting, which GTK and the
//! desktop's own apps follow.
use crate::hyprland;
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    env, fs,
    path::PathBuf,
    process::Command,
    rc::Rc,
};

/// How many seconds a new scale or refresh rate is tried. Unless the person
/// keeps it in that time it goes back, so a setting the monitor cannot show
/// never leaves them without a picture.
const TRIAL: u32 = 15;

/// The scales offered, where they divide the monitor's pixels evenly.
const SCALES: [f64; 9] = [1.0, 1.25, 1.5, 1.6, 1.75, 2.0, 2.5, 3.0, 4.0];

/// The narrowest a scaled monitor may get, in the pixels apps count in.
const NARROWEST: f64 = 960.0;

/// How small and how large text may be set, as a share of its usual size.
const TEXT: (f64, f64) = (0.8, 1.5);

/// Where the size of text is kept.
const INTERFACE: (&str, &str) = ("org.gnome.desktop.interface", "text-scaling-factor");

/// What Hyprland is told about one monitor.
#[derive(Clone, Debug, PartialEq)]
struct Setting {
    size: (i64, i64),
    rate: f64,
    at: (i64, i64),
    scale: f64,
    turned: i64,
}

#[derive(Clone, Debug, PartialEq)]
struct Monitor {
    /// The socket it is plugged into, such as HDMI-A-1.
    name: String,
    /// Maker, model and serial number, which stay the same in any socket.
    description: String,
    /// What a person calls it.
    title: String,
    set: Setting,
    millimetres: (f64, f64),
    modes: Vec<(i64, i64, f64)>,
    main: bool,
}

/// Whether a name is one Hyprland gives a socket: letters, digits and dashes.
fn plain(name: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '-';
    !name.is_empty() && name.len() <= 32 && name.chars().all(fits)
}

/// Reads a mode as Hyprland lists it: `3840x2160@60.00Hz`.
fn mode(text: &str) -> Option<(i64, i64, f64)> {
    let (size, rate) = text.strip_suffix("Hz")?.split_once('@')?;
    let (width, height) = size.split_once('x')?;
    Some((
        width.parse().ok()?,
        height.parse().ok()?,
        rate.parse().ok()?,
    ))
}

/// Reads Hyprland's `j/monitors` reply. A monitor that is off, or whose
/// name could not be put in a setting safely, is left out.
fn monitors(reply: &str) -> Option<Vec<Monitor>> {
    let reply: Value = serde_json::from_str(reply).ok()?;
    let read = |monitor: &Value| {
        let text = |key: &str| monitor[key].as_str().unwrap_or_default().trim().to_owned();
        let whole = |key: &str| monitor[key].as_i64();
        let name = Some(text("name")).filter(|name| plain(name))?;
        if monitor["disabled"] == true {
            return None;
        }
        let modes = monitor["availableModes"].as_array();
        let modes = modes.map(|modes| modes.iter().filter_map(|each| mode(each.as_str()?)));
        Some(Monitor {
            title: Some(text("model"))
                .filter(|model| !model.is_empty())
                .unwrap_or_else(|| name.clone()),
            description: text("description"),
            set: Setting {
                size: (whole("width")?, whole("height")?),
                rate: monitor["refreshRate"].as_f64()?,
                at: (whole("x")?, whole("y")?),
                scale: monitor["scale"].as_f64()?,
                turned: whole("transform").unwrap_or(0),
            },
            millimetres: (
                monitor["physicalWidth"].as_f64().unwrap_or(0.0),
                monitor["physicalHeight"].as_f64().unwrap_or(0.0),
            ),
            modes: modes.map(Iterator::collect).unwrap_or_default(),
            main: monitor["focused"] == true,
            name,
        })
    };
    Some(reply.as_array()?.iter().filter_map(read).collect())
}

impl Monitor {
    /// The refresh rates it offers at its size now, fastest first. A rate a
    /// thousandth under a whole one, kept for old television, is left out
    /// where the whole one is offered.
    fn rates(&self) -> Vec<f64> {
        let here = |(width, height, _): &&(i64, i64, f64)| (*width, *height) == self.set.size;
        let mut rates: Vec<f64> = self.modes.iter().filter(here).map(|mode| mode.2).collect();
        rates.push(self.set.rate);
        rates
            .iter_mut()
            .for_each(|rate| *rate = (*rate * 100.0).round() / 100.0);
        rates.sort_by(|a, b| b.total_cmp(a));
        rates.dedup();
        let whole: Vec<f64> = rates
            .iter()
            .copied()
            .filter(|rate| rate.fract() == 0.0)
            .collect();
        let shadow = |rate: f64| {
            whole
                .iter()
                .any(|whole| (whole / 1.001 - rate).abs() < 0.02)
        };
        let now = (self.set.rate * 100.0).round() / 100.0;
        rates.retain(|rate| *rate == now || !shadow(*rate));
        rates
    }

    /// The scales it can show: those that divide its pixels evenly and
    /// leave room to work in, and the one it has now.
    fn scales(&self) -> Vec<f64> {
        let (width, height) = (self.set.size.0 as f64, self.set.size.1 as f64);
        let even = |scale: f64| (width / scale).fract() == 0.0 && (height / scale).fract() == 0.0;
        let fits =
            |scale: &f64| *scale == self.set.scale || even(*scale) && width / scale >= NARROWEST;
        let mut scales: Vec<f64> = SCALES.into_iter().filter(fits).collect();
        if !scales.contains(&self.set.scale) {
            scales.push(self.set.scale);
            scales.sort_by(f64::total_cmp);
        }
        scales
    }

    /// Pixels to the inch, when the monitor says how large it is.
    fn density(&self) -> Option<i64> {
        let (width, height) = self.millimetres;
        let across = width.hypot(height) / 25.4;
        let pixels = (self.set.size.0 as f64).hypot(self.set.size.1 as f64);
        (across > 1.0).then(|| (pixels / across).round() as i64)
    }
}

/// The line of configuration that gives a monitor a setting.
fn line(output: &str, set: &Setting) -> String {
    format!(
        "hl.monitor({{ output = \"{output}\", mode = \"{}x{}@{:.2}\", position = \"{}x{}\", scale = {}, transform = {} }})",
        set.size.0, set.size.1, set.rate, set.at.0, set.at.1, set.scale, set.turned
    )
}

/// What is kept for a monitor between sessions: its description, then its
/// mode, place, scale and turn, with tabs between. The session's script
/// reads these lines as text and never runs them.
fn kept(description: &str, set: &Setting) -> String {
    let spaced = |c: char| if c.is_control() { ' ' } else { c };
    let described: String = description.chars().map(spaced).collect();
    format!(
        "{described}\t{}x{}@{:.2}\t{}x{}\t{}\t{}",
        set.size.0, set.size.1, set.rate, set.at.0, set.at.1, set.scale, set.turned
    )
}

/// The kept lines with one monitor's line added or put in place of its old one.
fn keeping(lines: &str, description: &str, set: &Setting) -> String {
    let new = kept(description, set);
    let named = new.split('\t').next().unwrap_or_default().to_owned();
    let other = |line: &&str| !line.is_empty() && line.split('\t').next() != Some(&named);
    let mut all: Vec<&str> = lines.lines().filter(other).collect();
    all.push(&new);
    all.join("\n") + "\n"
}

/// Where the person's choices for their monitors are kept.
fn choices() -> Option<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))?;
    Some(state.join("colibrium/displays"))
}

fn keep(monitors: &[Monitor]) {
    let Some(path) = choices().filter(|_| !monitors.is_empty()) else {
        return;
    };
    let mut lines = fs::read_to_string(&path).unwrap_or_default();
    for monitor in monitors.iter().filter(|each| !each.description.is_empty()) {
        lines = keeping(&lines, &monitor.description, &monitor.set);
    }
    let written = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&path, lines));
    if let Err(err) = written {
        eprintln!("Could not keep the monitors' settings: {err}");
    }
}

/// A monitor that takes its brightness over the cable.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Lamp {
    /// The line to it, as `ddcutil` counts them.
    bus: u32,
    /// Its brightness, from 0 to 1.
    now: f64,
    /// What it counts as full.
    full: f64,
}

/// Reads `ddcutil detect --brief`: the line to each socket's monitor.
fn buses(detected: &str) -> HashMap<String, u32> {
    let mut found = HashMap::new();
    let mut bus = None;
    for line in detected.lines().map(str::trim) {
        if let Some(path) = line.strip_prefix("I2C bus:") {
            bus = path
                .trim()
                .strip_prefix("/dev/i2c-")
                .and_then(|n| n.parse().ok());
        } else if let Some(socket) = line.strip_prefix("DRM connector:") {
            // `card1-HDMI-A-1` is the socket HDMI-A-1 of the first card.
            let name = socket.trim().split_once('-').map(|(_, name)| name);
            if let (Some(bus), Some(name)) = (bus.take(), name) {
                found.insert(name.to_owned(), bus);
            }
        }
    }
    found
}

/// Reads `VCP 10 C 60 100`: the brightness now and what counts as full.
fn brightness(line: &str) -> Option<(f64, f64)> {
    let mut words = line.split_whitespace();
    if (words.next()?, words.next()?) != ("VCP", "10") {
        return None;
    }
    let (now, full): (f64, f64) = (words.nth(1)?.parse().ok()?, words.next()?.parse().ok()?);
    (full > 0.0 && now >= 0.0).then_some(((now / full).min(1.0), full))
}

fn said(with: &[&str]) -> Option<String> {
    let output = Command::new("ddcutil").args(with).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

/// Asks every monitor for its brightness. This takes a third of a second
/// for each, so it is called on another thread.
fn lamps() -> HashMap<String, Lamp> {
    let found = said(&["detect", "--brief"]).map(|detected| buses(&detected));
    let lamp = |(name, bus): (String, u32)| {
        let read = said(&["--bus", &bus.to_string(), "getvcp", "10", "--brief"])?;
        let (now, full) = brightness(&read)?;
        Some((name, Lamp { bus, now, full }))
    };
    found
        .unwrap_or_default()
        .into_iter()
        .filter_map(lamp)
        .collect()
}

/// Sets a monitor's brightness. This waits for the monitor, a fifth of a
/// second, so it is called on another thread.
fn shine(lamp: Lamp) -> bool {
    let (bus, value) = (
        lamp.bus.to_string(),
        (lamp.now * lamp.full).round().to_string(),
    );
    said(&["--bus", &bus, "setvcp", "10", &value, "--noverify"]).is_some()
}

/// What a page may ask for. A monitor is named for all but the size of text.
#[derive(Debug, Default, PartialEq)]
pub struct Change {
    name: Option<String>,
    scale: Option<f64>,
    rate: Option<f64>,
    at: Option<(i64, i64)>,
    brightness: Option<f64>,
    text: Option<f64>,
}

/// Reads { name, scale, rate, x, y, brightness } or { text }. `None` if
/// nothing is asked for or anything is not what it should be.
pub fn change(input: &Value) -> Option<Change> {
    let number = |key: &str, least: f64, most: f64| match &input[key] {
        Value::Null => Some(None),
        value => Some(Some(value.as_f64().filter(|n| (least..=most).contains(n))?)),
    };
    let place = |key: &str| match &input[key] {
        Value::Null => Some(None),
        value => Some(Some(value.as_i64().filter(|n| n.abs() <= 100_000)?)),
    };
    let name = match &input["name"] {
        Value::Null => None,
        name => Some(name.as_str().filter(|name| plain(name))?.to_owned()),
    };
    let at = match (place("x")?, place("y")?) {
        (Some(x), Some(y)) => Some((x, y)),
        (None, None) => None,
        _ => return None,
    };
    let change = Change {
        scale: number("scale", 0.5, 8.0)?,
        rate: number("rate", 1.0, 1000.0)?,
        brightness: number("brightness", 0.0, 1.0)?,
        // Text moves in steps of a twentieth.
        text: number("text", TEXT.0, TEXT.1)?.map(|text| (text * 20.0).round() / 20.0),
        name,
        at,
    };
    let on_monitor = change.scale.or(change.rate).or(change.brightness).is_some() || at.is_some();
    match (on_monitor, &change.name, change.text) {
        (true, None, _) | (false, Some(_), _) | (false, None, None) => None,
        _ => Some(change),
    }
}

/// A scale or rate being tried: what to go back to, and the time left.
struct Trial {
    before: Vec<(String, Setting)>,
    left: u32,
    timer: glib::SourceId,
}

/// One page's hold on the monitors.
pub struct Screens {
    changed: Box<dyn Fn()>,
    text: Option<gio::Settings>,
    /// The brightness of each monitor that was asked. `None` inside is one
    /// that does not take its brightness from the computer.
    lamps: RefCell<Option<HashMap<String, Lamp>>>,
    looking: Cell<bool>,
    /// Brightness asked for and not yet set, and whether one is being set.
    wanted: RefCell<HashMap<String, Lamp>>,
    shining: Cell<bool>,
    trial: RefCell<Option<Trial>>,
    /// Hears from the compositor when a monitor comes or goes.
    hearing: RefCell<Option<glib::JoinHandle<()>>>,
}

/// How large the person set text, 1 being usual, where the setting exists.
pub fn text() -> Option<f64> {
    gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(INTERFACE.0, true))
        .filter(|schema| schema.has_key(INTERFACE.1))
        .map(|_| gio::Settings::new(INTERFACE.0).double(INTERFACE.1))
}

impl Screens {
    /// `changed` is called whenever the value may have changed.
    pub fn new(changed: impl Fn() + 'static) -> Rc<Screens> {
        let known = gio::SettingsSchemaSource::default()
            .and_then(|source| source.lookup(INTERFACE.0, true))
            .is_some_and(|schema| schema.has_key(INTERFACE.1));
        let screens = Rc::new(Screens {
            changed: Box::new(changed),
            text: known.then(|| gio::Settings::new(INTERFACE.0)),
            lamps: RefCell::default(),
            looking: Cell::default(),
            wanted: RefCell::default(),
            shining: Cell::default(),
            trial: RefCell::default(),
            hearing: RefCell::default(),
        });
        let weak = Rc::downgrade(&screens);
        let heard = hyprland::follow_monitors(move || {
            if let Some(screens) = weak.upgrade() {
                // A monitor that has just come has not been asked its brightness.
                screens.look();
                (screens.changed)();
            }
        });
        screens.hearing.replace(heard);
        if let Some(text) = &screens.text {
            let weak = Rc::downgrade(&screens);
            text.connect_changed(Some(INTERFACE.1), move |_, _| {
                if let Some(screens) = weak.upgrade() {
                    (screens.changed)();
                }
            });
        }
        screens
    }

    fn monitors(&self) -> Option<Vec<Monitor>> {
        monitors(&hyprland::monitors()?)
    }

    /// Asks the monitors for their brightness again, off this thread, and
    /// says so when they have answered.
    pub fn look(self: &Rc<Self>) {
        if self.looking.replace(true) {
            return;
        }
        let screens = self.clone();
        glib::spawn_future_local(async move {
            let found = gio::spawn_blocking(lamps).await.unwrap_or_default();
            screens.looking.set(false);
            // A brightness the person is moving right now is the newer one.
            if !screens.shining.get() {
                screens.lamps.replace(Some(found));
                (screens.changed)();
            }
        });
    }

    /// { monitors: [{ name, title, width, height, rate, scale, x, y, ppi,
    /// rates, scales, brightness, main }], text, keep }. `None` without a
    /// Hyprland session.
    pub fn value(&self) -> Option<Value> {
        let lamps = self.lamps.borrow();
        let light = |name: &str| match lamps.as_ref() {
            // Not asked yet.
            None => Value::Null,
            Some(lamps) => lamps.get(name).map_or(json!(false), |lamp| json!(lamp.now)),
        };
        let shown = |monitor: &Monitor| {
            json!({
                "name": monitor.name,
                "title": monitor.title,
                "width": monitor.set.size.0,
                "height": monitor.set.size.1,
                "rate": (monitor.set.rate * 100.0).round() / 100.0,
                "scale": monitor.set.scale,
                "x": monitor.set.at.0,
                "y": monitor.set.at.1,
                "turned": monitor.set.turned,
                "ppi": monitor.density(),
                "rates": monitor.rates(),
                "scales": monitor.scales(),
                "brightness": light(&monitor.name),
                "main": monitor.main,
            })
        };
        let monitors: Vec<Value> = self.monitors()?.iter().map(shown).collect();
        Some(json!({
            "monitors": monitors,
            "text": self.text.as_ref().map(|text| text.double(INTERFACE.1)),
            "keep": self.trial.borrow().as_ref().map(|trial| trial.left),
        }))
    }

    /// Makes the change, or says why not.
    pub fn set(self: &Rc<Self>, change: &Change) -> Result<(), &'static str> {
        if let Some(size) = change.text {
            let text = self
                .text
                .as_ref()
                .ok_or("This desktop has no setting for the size of text.")?;
            text.set_double(INTERFACE.1, size)
                .map_err(|_| "The size of text could not be changed.")?;
        }
        let Some(name) = &change.name else {
            return Ok(());
        };
        let monitors = self
            .monitors()
            .ok_or("The desktop could not read its monitors.")?;
        let monitor = monitors.iter().find(|monitor| &monitor.name == name);
        let monitor = monitor.ok_or("No monitor of that name is connected.")?;
        if let Some(brightness) = change.brightness {
            self.dim(name, brightness)?;
        }
        let near = |a: f64, b: f64| (a - b).abs() < 0.006;
        let mut next = monitor.set.clone();
        if let Some(scale) = change.scale {
            let offered = monitor.scales().into_iter().find(|each| near(*each, scale));
            next.scale = offered.ok_or("That monitor cannot show that scale.")?;
        }
        if let Some(rate) = change.rate {
            let offered = monitor.rates().into_iter().find(|each| near(*each, rate));
            next.rate = offered.ok_or("That monitor does not offer that refresh rate.")?;
        }
        if let Some(at) = change.at {
            next.at = at;
        }
        let tried = next.scale != monitor.set.scale || !near(next.rate, monitor.set.rate);
        if !tried && next.at == monitor.set.at {
            return Ok(());
        }
        hyprland::eval(&line(name, &next))
            .map_err(|_| "The compositor did not take that setting.")?;
        match tried {
            true => self.try_out(name, &monitor.set),
            // A monitor moved beside another is no risk, and is kept at once.
            false if self.trial.borrow().is_none() => {
                let moved = Monitor {
                    set: next,
                    ..monitor.clone()
                };
                keep(&[moved]);
            }
            false => {}
        }
        (self.changed)();
        Ok(())
    }

    /// Starts the time in which a new setting must be kept, or starts it
    /// again if one is being tried already.
    fn try_out(self: &Rc<Self>, name: &str, before: &Setting) {
        let mut trial = self.trial.borrow_mut();
        if let Some(trial) = trial.as_mut() {
            trial.left = TRIAL;
            if !trial.before.iter().any(|(tried, _)| tried == name) {
                trial.before.push((name.to_owned(), before.clone()));
            }
            return;
        }
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_seconds_local(1, move || {
            let Some(screens) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let over = {
                let mut trial = screens.trial.borrow_mut();
                let Some(trial) = trial.as_mut() else {
                    return glib::ControlFlow::Break;
                };
                trial.left = trial.left.saturating_sub(1);
                trial.left == 0
            };
            if over {
                // This timer ends by itself, so it is not taken away twice.
                if let Some(trial) = screens.trial.take() {
                    restore(&trial.before);
                }
            }
            (screens.changed)();
            match over {
                true => glib::ControlFlow::Break,
                false => glib::ControlFlow::Continue,
            }
        });
        *trial = Some(Trial {
            before: vec![(name.to_owned(), before.clone())],
            left: TRIAL,
            timer,
        });
    }

    /// Ends a trial: the person keeps what they see, or it goes back now.
    /// False if nothing was being tried.
    pub fn settle(&self, kept: bool) -> bool {
        let Some(trial) = self.trial.take() else {
            return false;
        };
        trial.timer.remove();
        match kept {
            true => {
                let tried =
                    |monitor: &Monitor| trial.before.iter().any(|(name, _)| name == &monitor.name);
                let now = self.monitors().unwrap_or_default();
                let chosen: Vec<Monitor> = now.into_iter().filter(tried).collect();
                keep(&chosen);
            }
            false => restore(&trial.before),
        }
        (self.changed)();
        true
    }

    /// Sets a monitor's brightness, off this thread. While the person moves
    /// a slider only the newest value waits, so the monitor is never sent
    /// a queue of old ones.
    fn dim(self: &Rc<Self>, name: &str, brightness: f64) -> Result<(), &'static str> {
        let lamp = {
            let mut lamps = self.lamps.borrow_mut();
            let lamp = lamps.as_mut().and_then(|lamps| lamps.get_mut(name));
            let lamp =
                lamp.ok_or("That monitor does not take its brightness from the computer.")?;
            lamp.now = brightness;
            *lamp
        };
        self.wanted.borrow_mut().insert(name.to_owned(), lamp);
        if self.shining.replace(true) {
            return Ok(());
        }
        let screens = self.clone();
        glib::spawn_future_local(async move {
            loop {
                let next = {
                    let mut wanted = screens.wanted.borrow_mut();
                    let name = wanted.keys().next().cloned();
                    name.and_then(|name| wanted.remove(&name))
                };
                let Some(lamp) = next else { break };
                let _ = gio::spawn_blocking(move || shine(lamp)).await;
            }
            screens.shining.set(false);
        });
        Ok(())
    }
}

impl Drop for Screens {
    /// A setting nobody kept goes back when the page that asked for it goes.
    fn drop(&mut self) {
        if let Some(hearing) = self.hearing.take() {
            hearing.abort();
        }
        if let Some(trial) = self.trial.take() {
            trial.timer.remove();
            restore(&trial.before);
        }
    }
}

fn restore(before: &[(String, Setting)]) {
    for (name, set) in before {
        if let Err(err) = hyprland::eval(&line(name, set)) {
            eprintln!("Could not put {name} back as it was: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = r#"[{ "name": "HDMI-A-1", "description": "BNQ BenQ RD320U K6S0", "model": "BenQ RD320U",
        "width": 3840, "height": 2160, "physicalWidth": 700, "physicalHeight": 390, "refreshRate": 60.0,
        "x": 0, "y": 0, "scale": 1.0, "transform": 0, "focused": true, "disabled": false,
        "availableModes": ["3840x2160@60.00Hz", "3840x2160@60.00Hz", "3840x2160@59.94Hz", "3840x2160@50.00Hz",
            "3840x2160@30.00Hz", "3840x2160@29.97Hz", "3840x2160@23.98Hz", "1920x1080@60.00Hz", "1920x1080@120.00Hz"] },
      { "name": "DP-2", "description": "Off", "model": "", "width": 1920, "height": 1080, "refreshRate": 60.0,
        "x": 3840, "y": 0, "scale": 1.0, "disabled": true, "availableModes": [] },
      { "name": "bad\"name", "width": 1, "height": 1, "refreshRate": 60.0, "x": 0, "y": 0, "scale": 1.0 }]"#;

    fn benq() -> Monitor {
        monitors(REPLY).unwrap().remove(0)
    }

    #[test]
    fn reads_the_monitors_that_are_on() {
        let all = monitors(REPLY).unwrap();
        assert_eq!(all.len(), 1);
        let monitor = &all[0];
        assert_eq!(
            (monitor.name.as_str(), monitor.title.as_str()),
            ("HDMI-A-1", "BenQ RD320U")
        );
        assert_eq!(
            (monitor.set.size, monitor.set.at, monitor.main),
            ((3840, 2160), (0, 0), true)
        );
        assert_eq!(monitor.density(), Some(140));
        assert_eq!(monitors("nothing"), None);
    }

    #[test]
    fn offers_the_rates_of_its_size_without_the_television_ones() {
        assert_eq!(benq().rates(), [60.0, 50.0, 30.0, 23.98]);
        // The rate in use is always offered, even one that would be left out.
        let mut odd = benq();
        odd.set.rate = 59.94;
        assert_eq!(odd.rates(), [60.0, 59.94, 50.0, 30.0, 23.98]);
    }

    #[test]
    fn offers_the_scales_that_divide_its_pixels() {
        assert_eq!(benq().scales(), [1.0, 1.25, 1.5, 1.6, 2.0, 2.5, 3.0, 4.0]);
        let mut small = benq();
        small.set.size = (1920, 1080);
        assert_eq!(small.scales(), [1.0, 1.25, 1.5, 1.6, 2.0]);
        // The scale in use is offered whatever it is.
        small.set.scale = 1.2;
        assert_eq!(small.scales(), [1.0, 1.2, 1.25, 1.5, 1.6, 2.0]);
    }

    #[test]
    fn writes_a_setting_as_hyprland_reads_it() {
        let mut set = benq().set;
        (set.scale, set.rate, set.at) = (1.5, 59.94, (-2560, 0));
        assert_eq!(
            line("HDMI-A-1", &set),
            "hl.monitor({ output = \"HDMI-A-1\", mode = \"3840x2160@59.94\", position = \"-2560x0\", scale = 1.5, transform = 0 })"
        );
    }

    #[test]
    fn keeps_one_line_for_each_monitor() {
        let mut set = benq().set;
        let first = keeping("", "BNQ BenQ\tRD320U", &set);
        assert_eq!(first, "BNQ BenQ RD320U\t3840x2160@60.00\t0x0\t1\t0\n");
        set.scale = 2.0;
        let both = keeping(&keeping(&first, "Other", &set), "BNQ BenQ RD320U", &set);
        assert_eq!(
            both,
            "Other\t3840x2160@60.00\t0x0\t2\t0\nBNQ BenQ RD320U\t3840x2160@60.00\t0x0\t2\t0\n"
        );
    }

    #[test]
    fn finds_the_line_to_each_monitor_and_reads_its_brightness() {
        let detected = "Display 1\n   I2C bus:          /dev/i2c-1\n   DRM connector:    card1-HDMI-A-1\n   Monitor:          BNQ:BenQ RD320U:K6S\n\nInvalid display\n   I2C bus:          /dev/i2c-7\n   Monitor: x\n\nDisplay 2\n   I2C bus:  /dev/i2c-12\n   DRM connector:    card1-DP-3\n";
        let found = buses(detected);
        assert_eq!((found.len(), found["HDMI-A-1"], found["DP-3"]), (2, 1, 12));
        assert_eq!(brightness("VCP 10 C 60 100\n"), Some((0.6, 100.0)));
        assert_eq!(brightness("VCP 10 C 300 255"), Some((1.0, 255.0)));
        assert_eq!(brightness("VCP 10 ERR"), None);
        assert_eq!(brightness("VCP 12 C 60 100"), None);
    }

    #[test]
    fn takes_only_changes_that_make_sense() {
        let asked = |input| change(&input);
        let scale = asked(json!({ "name": "HDMI-A-1", "scale": 1.5 })).unwrap();
        assert_eq!(
            (scale.name.as_deref(), scale.scale),
            (Some("HDMI-A-1"), Some(1.5))
        );
        assert_eq!(
            asked(json!({ "name": "DP-1", "x": -1920, "y": 0 }))
                .unwrap()
                .at,
            Some((-1920, 0))
        );
        assert_eq!(asked(json!({ "text": 1.12 })).unwrap().text, Some(1.1));
        // A monitor's setting needs its name, and a name needs a setting.
        assert_eq!(asked(json!({ "scale": 2 })), None);
        assert_eq!(asked(json!({ "name": "DP-1" })), None);
        assert_eq!(asked(json!({ "name": "DP-1", "x": 10 })), None);
        // A name is only ever a socket's, so it cannot carry configuration.
        assert_eq!(
            asked(json!({ "name": "x\" }) os.exit() --", "scale": 2 })),
            None
        );
        assert_eq!(asked(json!({ "name": "DP-1", "brightness": 1.2 })), None);
        assert_eq!(asked(json!({ "name": "DP-1", "scale": "2" })), None);
        assert_eq!(asked(json!({ "text": 3 })), None);
        assert_eq!(asked(json!({})), None);
    }
}
