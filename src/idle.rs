//! When the screen locks, when it goes dark and when the computer sleeps,
//! after a time with no keys and no pointer. And whether the person has
//! asked for none of that, for now.
//!
//! The times are kept with the desktop's other state, one to a line, in
//! seconds: `lock 300`. Nought is never. Being kept awake is a file that
//! lasts only as long as the login, so a computer that starts again locks
//! by itself again. `scripts/start-idle` reads both and starts the
//! system's idle service with them.
use serde_json::{Value, json};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

/// The script beside the desktop's programs that starts what watches for idle time.
pub const START: &str = "start-idle";
/// The shortest time, and the longest: a minute and a day.
const SPAN: std::ops::RangeInclusive<u64> = 60..=86_400;

/// The times, in seconds, and whether the computer is kept awake.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rest {
    pub lock: u32,
    pub screen: u32,
    pub sleep: u32,
    pub awake: bool,
}

impl Default for Rest {
    /// Locked after five minutes, dark after ten, asleep after thirty.
    fn default() -> Rest {
        Rest {
            lock: 300,
            screen: 600,
            sleep: 1800,
            awake: false,
        }
    }
}

/// A time a page may ask for: never, or whole minutes from one to a day's.
pub fn fits(seconds: u64) -> Option<u32> {
    let fits = seconds == 0 || (SPAN.contains(&seconds) && seconds.is_multiple_of(60));
    fits.then_some(seconds as u32)
}

/// The times a file holds. A line that is not a name and a time that fits
/// is passed over, and what is not named keeps the usual time.
pub fn read(text: &str) -> Rest {
    let mut rest = Rest::default();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        let (Some(name), Some(seconds), None) = (words.next(), words.next(), words.next()) else {
            continue;
        };
        let Some(seconds) = seconds.parse().ok().and_then(fits) else {
            continue;
        };
        match name {
            "lock" => rest.lock = seconds,
            "screen" => rest.screen = seconds,
            "sleep" => rest.sleep = seconds,
            _ => {}
        }
    }
    rest
}

/// The times as the file holds them.
pub fn written(rest: &Rest) -> String {
    format!(
        "lock {}\nscreen {}\nsleep {}\n",
        rest.lock, rest.screen, rest.sleep
    )
}

/// What a page is told: { on, lock, screen, sleep }.
pub fn value(rest: &Rest) -> Value {
    json!({ "on": rest.awake, "lock": rest.lock, "screen": rest.screen, "sleep": rest.sleep })
}

/// What a page asked to change, laid over what holds now: `on` as true or
/// false, and `lock`, `screen` and `sleep` in seconds, any of them.
pub fn change(now: &Rest, input: &Value) -> Result<Rest, &'static str> {
    const WRONG: &str = "Expected on as true or false, or lock, screen or sleep as whole minutes \
        in seconds, from 60 to 86400, or 0 for never.";
    let mut next = *now;
    let mut any = false;
    match input.get("on") {
        None => {}
        Some(Value::Bool(on)) => {
            next.awake = *on;
            any = true;
        }
        Some(_) => return Err(WRONG),
    }
    for (name, time) in [
        ("lock", &mut next.lock),
        ("screen", &mut next.screen),
        ("sleep", &mut next.sleep),
    ] {
        let Some(asked) = input.get(name) else {
            continue;
        };
        *time = asked.as_u64().and_then(fits).ok_or(WRONG)?;
        any = true;
    }
    match any {
        true => Ok(next),
        false => Err(WRONG),
    }
}

/// Where the times are kept.
pub fn state() -> Option<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))?;
    Some(state.join("colibrium/idle"))
}

/// The folder that lasts as long as the login. The file `awake` in it says
/// the computer is kept awake, and the idle service's settings are there.
pub fn run() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("clbr-idle"))
}

/// What holds in these two places.
pub fn held(state: &Path, run: &Path) -> Rest {
    let mut rest = fs::read_to_string(state).map_or_else(|_| Rest::default(), |text| read(&text));
    rest.awake = run.join("awake").exists();
    rest
}

/// What holds now.
pub fn now() -> Rest {
    match (state(), run()) {
        (Some(state), Some(run)) => held(&state, &run),
        _ => Rest::default(),
    }
}

/// Keeps the times and whether the computer is kept awake.
pub fn keep(state: &Path, run: &Path, rest: &Rest) -> io::Result<()> {
    let folder = state.parent().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(folder)?;
    fs::create_dir_all(run)?;
    let next = folder.join(format!(".idle.{}", std::process::id()));
    fs::write(&next, written(rest)).and_then(|()| fs::rename(&next, state))?;
    let awake = run.join("awake");
    match rest.awake {
        true => fs::write(awake, ""),
        false => match fs::remove_file(awake) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
            _ => Ok(()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_times_hold_until_the_person_sets_others() {
        assert_eq!(read(""), Rest::default());
        let rest = read("lock 60\nsleep 0\n");
        assert_eq!((rest.lock, rest.screen, rest.sleep), (60, 600, 0));
        assert_eq!(read(&written(&rest)), rest);
    }

    #[test]
    fn a_line_that_is_not_a_time_is_passed_over() {
        let text =
            "lock 5\nscreen -600\nsleep 90\nlock 120 now\nscreen 1e3\nlock; rm -rf ~\nother 300\n";
        assert_eq!(read(text), Rest::default());
        assert_eq!(read("lock 99999999999999999999\n"), Rest::default());
        assert_eq!(read("  screen   900  \n").screen, 900);
    }

    #[test]
    fn a_time_is_never_or_whole_minutes_up_to_a_day() {
        assert_eq!(fits(0), Some(0));
        assert_eq!(fits(60), Some(60));
        assert_eq!(fits(86_400), Some(86_400));
        for wrong in [1, 59, 61, 90, 86_460, u64::MAX] {
            assert_eq!(fits(wrong), None);
        }
    }

    #[test]
    fn a_page_changes_only_what_it_names() {
        let now = Rest::default();
        let next = change(&now, &json!({ "on": true })).unwrap();
        assert_eq!(next, Rest { awake: true, ..now });
        let next = change(&now, &json!({ "lock": 120, "sleep": 0 })).unwrap();
        assert_eq!(
            (next.lock, next.screen, next.sleep, next.awake),
            (120, 600, 0, false)
        );
        for wrong in [
            json!({}),
            json!({ "on": "yes" }),
            json!({ "lock": 30 }),
            json!({ "lock": "300" }),
            json!({ "screen": -60 }),
            json!({ "sleep": 90.5 }),
            json!({ "other": 300 }),
        ] {
            assert!(change(&now, &wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn being_kept_awake_lasts_as_long_as_its_file() {
        let place = env::temp_dir().join(format!("clbr-idle-test-{}", std::process::id()));
        let (state, run) = (place.join("state/idle"), place.join("run"));
        assert_eq!(held(&state, &run), Rest::default());
        let awake = Rest {
            lock: 120,
            awake: true,
            ..Rest::default()
        };
        keep(&state, &run, &awake).unwrap();
        assert_eq!(held(&state, &run), awake);
        assert_eq!(
            value(&awake),
            json!({ "on": true, "lock": 120, "screen": 600, "sleep": 1800 })
        );
        // The login ends, and its folder with it: the times stay.
        fs::remove_dir_all(&run).unwrap();
        assert_eq!(
            held(&state, &run),
            Rest {
                awake: false,
                ..awake
            }
        );
        keep(
            &state,
            &run,
            &Rest {
                awake: false,
                ..awake
            },
        )
        .unwrap();
        assert!(!run.join("awake").exists());
        fs::remove_dir_all(&place).unwrap();
    }
}
