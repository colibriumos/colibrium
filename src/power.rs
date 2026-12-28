//! Locks the screen, ends the session, and restarts or switches off the
//! computer: for an app the person allowed, and for the lock's own menu.
//!
//! Nothing here runs with more rights than the person. The lock is the
//! desktop's own program, the compositor ends its own session, and the
//! system decides whether the one at the screen may restart it or switch
//! it off without a password.
use crate::hyprland;
use std::{
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

/// The script beside the desktop's programs that starts the lock.
pub const LOCK: &str = "start-lock";

/// How long the lock is given to close the screen before the computer sleeps.
const CLOSING: Duration = Duration::from_secs(4);

/// What can be asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Lock,
    Sleep,
    Leave,
    Restart,
    Off,
}

/// The way a page named, if it is one.
pub fn way(name: &str) -> Option<Way> {
    match name {
        "lock" => Some(Way::Lock),
        "sleep" => Some(Way::Sleep),
        "leave" => Some(Way::Leave),
        "restart" => Some(Way::Restart),
        "off" => Some(Way::Off),
        _ => None,
    }
}

/// What `systemctl` is told for a way that ends the computer's run, and the
/// word for it in a sentence.
pub fn told(way: Way) -> Option<(&'static str, &'static str)> {
    match way {
        Way::Restart => Some(("reboot", "restart")),
        Way::Off => Some(("poweroff", "switch off")),
        Way::Lock | Way::Sleep | Way::Leave => None,
    }
}

/// Asks the system for one thing, without a password: where it wants one,
/// it refuses, and this says so.
fn ask(verb: &str, word: &str) -> Result<(), String> {
    let ran = Command::new("systemctl")
        .args(["--no-ask-password", verb])
        .output();
    match ran {
        Ok(ran) if ran.status.success() => Ok(()),
        Ok(ran) => {
            let said = String::from_utf8_lossy(&ran.stderr);
            let said = said.lines().next().unwrap_or_default().trim();
            Err(format!("The system would not {word}. {said}"))
        }
        Err(why) => Err(format!("The system would not {word}: {why}.")),
    }
}

/// Starts the lock. It is started once however often this is asked.
fn lock(home: &Path) -> Result<(), String> {
    let ran = Command::new(home.join(LOCK))
        .env("CLBR_HOME", home)
        .status();
    match ran {
        Ok(ran) if ran.success() => Ok(()),
        _ => Err("The desktop could not lock the screen.".to_owned()),
    }
}

/// Waits until the compositor says the screen is closed, for at most
/// `limit`. `asks` asks it, with `pause` between two askings.
pub fn closed(asks: impl Fn() -> Option<bool>, pause: Duration, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        if asks() == Some(true) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(pause);
    }
}

/// Restarts the computer or switches it off. It never asks for a password:
/// where the system wants one, it refuses and this says so.
pub fn end(way: Way) -> Result<(), String> {
    let Some((verb, word)) = told(way) else {
        return Err("Only a restart or switching off ends the computer's run.".to_owned());
    };
    ask(verb, word)
}

/// Does what was asked. `home` is the folder the desktop's programs are in.
/// This waits for the program it runs, so it is called off the main loop.
pub fn act(way: Way, home: &Path) -> Result<(), String> {
    match way {
        Way::Lock => lock(home),
        // A computer that sleeps wakes for whoever is there. It never
        // sleeps with the screen open.
        Way::Sleep => {
            lock(home)?;
            if !closed(hyprland::locked, Duration::from_millis(50), CLOSING) {
                let message = "The screen did not lock, so the computer was not put to sleep.";
                return Err(message.to_owned());
            }
            ask("suspend", "sleep")
        }
        Way::Leave => {
            hyprland::leave().map_err(|_| "The desktop could not end the session.".to_owned())
        }
        Way::Restart | Way::Off => end(way),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_five_ways_and_no_other() {
        assert_eq!(way("lock"), Some(Way::Lock));
        assert_eq!(way("sleep"), Some(Way::Sleep));
        assert_eq!(way("leave"), Some(Way::Leave));
        assert_eq!(way("restart"), Some(Way::Restart));
        assert_eq!(way("off"), Some(Way::Off));
        for other in ["", "reboot", "Lock", "off; rm", "suspend", "hibernate"] {
            assert_eq!(way(other), None);
        }
    }

    #[test]
    fn only_a_restart_and_switching_off_reach_the_system() {
        assert_eq!(told(Way::Restart), Some(("reboot", "restart")));
        assert_eq!(told(Way::Off), Some(("poweroff", "switch off")));
        assert_eq!(told(Way::Lock), None);
        assert_eq!(told(Way::Sleep), None);
        assert_eq!(told(Way::Leave), None);
        // Asked to end the run by a way that does not, it does nothing.
        assert!(end(Way::Lock).is_err());
        assert!(end(Way::Sleep).is_err());
        assert!(end(Way::Leave).is_err());
    }

    #[test]
    fn sleep_waits_for_the_screen_to_close_and_gives_up_if_it_does_not() {
        use std::cell::Cell;
        let asked = Cell::new(0);
        let third = || {
            asked.set(asked.get() + 1);
            Some(asked.get() >= 3)
        };
        assert!(closed(third, Duration::ZERO, CLOSING));
        assert_eq!(asked.get(), 3);
        // A compositor that never says so, or says nothing, is not taken for locked.
        let (began, limit) = (Instant::now(), Duration::from_millis(60));
        assert!(!closed(|| None, Duration::from_millis(10), limit));
        assert!(!closed(|| Some(false), Duration::from_millis(10), limit));
        assert!(began.elapsed() >= limit * 2);
    }
}
