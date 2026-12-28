//! Tries the desktop's keyboard shortcuts from a shell, with no page and no card:
//!   keys now
//!   keys name <held> <code>          held: super,ctrl,alt,shift  code: KeyE, Digit1, F5
//!   keys add <held> <code> <app>     an app's name, or a program's .desktop name
//!   keys remove "Super + E"
//!   keys set "Super + B" <held> <code>   other keys for a shortcut, the desktop's too
//!   keys reset "Super + Shift + B"       the keys the desktop gave it
//! It talks to the Hyprland of `WAYLAND_DISPLAY` and keeps the shortcuts
//! under `XDG_STATE_HOME`. An app is called by the name given: it does not
//! look for what is installed, which the desktop does before it adds one.
use colibrium::{keys, wifi::Trouble};
use serde_json::{Value, json};
use std::process::ExitCode;

fn pressed(held: &str, code: &str) -> Value {
    let has = |name| held.split(',').any(|word| word == name);
    json!({ "super": has("super"), "ctrl": has("ctrl"), "alt": has("alt"), "shift": has("shift"), "code": code })
}

fn said(done: Result<Value, Trouble>) -> ExitCode {
    match done {
        Ok(value) => {
            println!("{value:#}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            println!("{}: {}", why.name, why.message);
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let named = |id: &str| Some(id.to_owned());
    let read = |held, code| {
        keys::pressed(&pressed(held, code)).map_err(|why| Trouble {
            status: 400,
            name: "TypeError",
            message: why.to_owned(),
        })
    };
    match words[..] {
        ["now"] => said(keys::now(named)),
        ["name", held, code] => said(read(held, code).and_then(|keys| keys::name(&keys, named))),
        ["add", held, code, app] if keys::opens(app) => said(
            read(held, code).and_then(|keys| keys::add(&keys, app, named).map(|()| json!("added"))),
        ),
        ["remove", read] => said(keys::remove(read).map(|()| json!("removed"))),
        ["set", now, held, code] => {
            said(read(held, code).and_then(|to| keys::set(now, &to, named).map(|()| json!("set"))))
        }
        ["reset", now] => said(keys::reset(now, named).map(|()| json!("reset"))),
        _ => {
            eprintln!(
                "usage: keys now | name <held> <code> | add <held> <code> <app> | remove <keys>"
            );
            ExitCode::from(2)
        }
    }
}
