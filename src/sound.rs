//! How loud this computer is. PipeWire keeps the level. The desktop reads
//! and sets it with `wpctl`, and hears of changes from `pactl subscribe`,
//! so a change made by a key, by another program or by the monitor's own
//! buttons is seen the same way.
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    process::Command,
    rc::Rc,
};

/// The output in use, as `wpctl` names it.
const OUT: &str = "@DEFAULT_AUDIO_SINK@";

/// How long to wait before listening again when the sound system is not there.
const AGAIN: u32 = 5;

/// Reads `Volume: 0.45 [MUTED]`: the level from 0 to 1, and whether it is muted.
fn level(line: &str) -> Option<(f64, bool)> {
    let mut words = line.split_whitespace();
    if words.next()? != "Volume:" {
        return None;
    }
    let volume: f64 = words.next()?.parse().ok()?;
    let volume = Some(volume).filter(|volume| volume.is_finite())?;
    Some((volume.clamp(0.0, 1.0), words.next() == Some("[MUTED]")))
}

/// The name of an output from what `wpctl inspect` prints about it. A
/// monitor or a headset is described as the card it hangs on with its own
/// name in brackets at the end, and then its own name is the one to show.
fn named(about: &str) -> Option<String> {
    let value = |key: &str| {
        about.lines().find_map(|line| {
            let (name, value) = line.trim_start_matches([' ', '*']).split_once(" = ")?;
            let value = value.trim().trim_matches('"');
            (name.trim() == key && !value.is_empty()).then(|| value.to_owned())
        })
    };
    let (described, short) = (value("node.description"), value("node.nick"));
    match (described, short) {
        (Some(described), Some(short)) if described.ends_with(&format!("[{short}]")) => Some(short),
        (described, short) => described.or(short),
    }
}

fn said(program: &str, with: &[&str]) -> Option<String> {
    let output = Command::new(program).args(with).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

/// The level of the output in use, and whether it is muted. `None` when
/// there is no sound system or nothing to play through.
fn heard() -> Option<(f64, bool)> {
    level(&said("wpctl", &["get-volume", OUT])?)
}

/// What the output in use is called.
fn output() -> Option<String> {
    said("wpctl", &["inspect", OUT]).and_then(|about| named(&about))
}

/// The sound now: { volume, muted, output }. `None` when there is no sound
/// system or nothing to play through. This waits for `wpctl`, so it is
/// called on another thread.
pub fn now() -> Option<Value> {
    let (volume, muted) = heard()?;
    Some(json!({ "volume": volume, "muted": muted, "output": output() }))
}

/// What a page may ask for: a level from 0 to 1, muted or not, or both.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub volume: Option<f64>,
    pub muted: Option<bool>,
}

/// Reads { volume, muted }. `None` if neither is there or either is not
/// what it should be.
pub fn change(input: &Value) -> Option<Change> {
    let volume = match &input["volume"] {
        Value::Null => None,
        level => Some(level.as_f64().filter(|level| (0.0..=1.0).contains(level))?),
    };
    let muted = match &input["muted"] {
        Value::Null => None,
        muted => Some(muted.as_bool()?),
    };
    let change = Change { volume, muted };
    (change.volume.is_some() || change.muted.is_some()).then_some(change)
}

/// Makes the change. False when the sound system would not take it. This
/// waits for `wpctl`, so it is called on another thread.
pub fn set(change: &Change) -> bool {
    let ran = |with: &[&str]| {
        let status = Command::new("wpctl").args(with).status();
        status.is_ok_and(|status| status.success())
    };
    let level = change.volume.map(|volume| format!("{volume:.2}"));
    // The level never passes 1, which is as loud as the output goes undistorted.
    let loud = level.is_none_or(|level| ran(&["set-volume", "-l", "1", OUT, &level]));
    let quiet = change
        .muted
        .is_none_or(|muted| ran(&["set-mute", OUT, if muted { "1" } else { "0" }]));
    loud && quiet
}

/// Whether a line from `pactl subscribe` is about an output or about which
/// output is in use. A program starting or stopping its own sound is not.
fn about_output(line: &str) -> bool {
    line.contains(" on sink #") || line.contains(" on server")
}

/// Whether a line can only mean that an output's level or mute changed. Any
/// other line about outputs may mean the sound now plays somewhere else.
fn same_output(line: &str) -> bool {
    line.contains("'change' on sink #")
}

/// What a listener keeps between readings.
#[derive(Default)]
struct Reading {
    /// A reading is under way.
    busy: Cell<bool>,
    /// Something changed while it was, so another must follow.
    again: Cell<bool>,
    /// The output may have changed, so its name must be read too.
    moved: Cell<bool>,
    /// The name of the output, once read. `None` inside is an output with no name.
    name: RefCell<Option<Option<String>>>,
}

/// Reads the sound and passes it on. A change is read as it is heard of,
/// with no wait, so a key shows its effect at once. Changes that come while
/// a reading is under way are read once more after it, so the last reading
/// passed on is never older than the last change.
fn read(reading: &Rc<Reading>, changed: &Rc<dyn Fn(Option<Value>)>) {
    if reading.busy.replace(true) {
        return reading.again.set(true);
    }
    let (reading, changed) = (reading.clone(), changed.clone());
    glib::spawn_future_local(async move {
        loop {
            reading.again.set(false);
            // The name is read once, and again only when the output may be another.
            let known = reading.name.borrow().clone();
            let known = known.filter(|_| !reading.moved.replace(false));
            let sound = gio::spawn_blocking(move || {
                let (volume, muted) = heard()?;
                Some((volume, muted, known.unwrap_or_else(output)))
            });
            let sound = sound.await.ok().flatten();
            reading
                .name
                .replace(sound.as_ref().map(|(.., name)| name.clone()));
            changed(sound.map(|(volume, muted, output)| {
                json!({ "volume": volume, "muted": muted, "output": output })
            }));
            if !reading.again.get() {
                break;
            }
        }
        reading.busy.set(false);
    });
}

/// Listening for changes to the sound. It stops when this is let go.
pub struct Hearing {
    task: glib::JoinHandle<()>,
    listening: Rc<RefCell<Option<gio::Subprocess>>>,
}

impl Drop for Hearing {
    fn drop(&mut self) {
        self.task.abort();
        if let Some(listening) = self.listening.take() {
            listening.force_exit();
        }
    }
}

/// Calls `changed` with the sound now, and again whenever it may have
/// changed, until what it returns is let go. It hears `None` while there
/// is no sound system, and looks again every few seconds until one comes.
pub fn follow(changed: impl Fn(Option<Value>) + 'static) -> Hearing {
    let changed: Rc<dyn Fn(Option<Value>)> = Rc::new(changed);
    let listening: Rc<RefCell<Option<gio::Subprocess>>> = Rc::default();
    let kept = listening.clone();
    let reading = Rc::new(Reading::default());
    let task = glib::spawn_future_local(async move {
        loop {
            reading.moved.set(true);
            read(&reading, &changed);
            let launcher = gio::SubprocessLauncher::new(
                gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
            );
            // Its lines are matched as written, so they must not be translated.
            launcher.setenv("LC_ALL", "C", true);
            let started = launcher.spawn(&[OsStr::new("pactl"), OsStr::new("subscribe")]);
            if let Ok(started) = started {
                let pipe = started.stdout_pipe();
                kept.replace(Some(started));
                if let Some(pipe) = pipe {
                    let lines = gio::DataInputStream::new(&pipe);
                    while let Ok(Some(line)) =
                        lines.read_line_utf8_future(glib::Priority::DEFAULT).await
                    {
                        if about_output(&line) {
                            if !same_output(&line) {
                                reading.moved.set(true);
                            }
                            read(&reading, &changed);
                        }
                    }
                }
                if let Some(ended) = kept.take() {
                    ended.force_exit();
                }
                // The sound system went away. Reading now finds nothing.
                read(&reading, &changed);
            }
            // Without the listener the level is still read, every few seconds.
            glib::timeout_future_seconds(AGAIN).await;
        }
    });
    Hearing { task, listening }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_level_and_whether_it_is_muted() {
        assert_eq!(level("Volume: 0.45\n"), Some((0.45, false)));
        assert_eq!(level("Volume: 0.50 [MUTED]\n"), Some((0.5, true)));
        // Above 1 the output distorts, so the desktop never shows more.
        assert_eq!(level("Volume: 1.30"), Some((1.0, false)));
        assert_eq!(level("Volume: loud"), None);
        assert_eq!(level("Volume: NaN"), None);
        assert_eq!(level(""), None);
    }

    #[test]
    fn names_the_output_as_a_person_would() {
        let about = "id 51, type PipeWire:Interface:Node\n    api.alsa.path = \"hdmi:0,1\"\n  * node.description = \"Radeon Digital Stereo (HDMI 2) [BenQ RD320U]\"\n  * node.nick = \"BenQ RD320U\"\n";
        assert_eq!(named(about).as_deref(), Some("BenQ RD320U"));
        let built_in = "  * node.description = \"Built-in Audio Analog Stereo\"\n  * node.nick = \"ALC897 Analog\"\n";
        assert_eq!(
            named(built_in).as_deref(),
            Some("Built-in Audio Analog Stereo")
        );
        let short = "  * node.nick = \"BenQ RD320U\"\n";
        assert_eq!(named(short).as_deref(), Some("BenQ RD320U"));
        assert_eq!(named("    node.name = \"alsa_output\"\n"), None);
    }

    #[test]
    fn takes_only_a_level_from_nothing_to_full() {
        let asked = |input| change(&input);
        assert_eq!(
            asked(json!({ "volume": 0.3 })),
            Some(Change {
                volume: Some(0.3),
                muted: None
            })
        );
        assert_eq!(
            asked(json!({ "muted": true, "volume": 1 })),
            Some(Change {
                volume: Some(1.0),
                muted: Some(true)
            })
        );
        assert_eq!(asked(json!({ "volume": 1.5 })), None);
        assert_eq!(asked(json!({ "volume": -0.1 })), None);
        assert_eq!(asked(json!({ "volume": "0.5" })), None);
        assert_eq!(asked(json!({ "muted": "yes" })), None);
        assert_eq!(asked(json!({})), None);
    }

    #[test]
    fn hears_changes_to_outputs_and_not_to_programs() {
        assert!(about_output("Event 'change' on sink #51"));
        assert!(about_output("Event 'change' on server"));
        assert!(about_output("Event 'new' on sink #60"));
        assert!(!about_output("Event 'change' on sink-input #79"));
        assert!(!about_output("Event 'new' on client #80"));
        assert!(!about_output("Event 'change' on source #52"));
        // Only a change to an output leaves the sound where it was.
        assert!(same_output("Event 'change' on sink #51"));
        assert!(!same_output("Event 'new' on sink #60"));
        assert!(!same_output("Event 'change' on server"));
    }
}
