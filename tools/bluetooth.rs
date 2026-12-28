//! Tries the desktop's Bluetooth from a shell, with no page and no card:
//!   bluetooth now | follow | search | on | off
//!   bluetooth connect <name> [yes|no] | disconnect <name> | forget <name>
//! A device is named as the list names it. `connect` pairs first if it has
//! to, prints the code BlueZ has for the person, and answers it with the
//! word given, or waits for BlueZ to give up without one. It asks nobody,
//! so it is for a test computer. `CLBR_BLUETOOTH_ADAPTER` names the radio
//! on a computer with more than one.
use colibrium::{bluetooth, wifi::Trouble};
use gtk::glib;
use std::{cell::Cell, rc::Rc};

/// The desktop's name for the device called `name`, searching if it is not known yet.
async fn named(name: &str) -> Option<String> {
    for round in 0..12 {
        let now = bluetooth::now().await?;
        let devices = now["devices"].as_array()?;
        let found = devices.iter().find(|device| device["name"] == name);
        if let Some(id) = found.and_then(|device| device["id"].as_str()) {
            return Some(id.to_owned());
        }
        if round == 0 {
            let _ = bluetooth::search().await;
        }
        glib::timeout_future_seconds(1).await;
    }
    None
}

fn main() -> glib::ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let context = glib::MainContext::default();
    let done = |done: Result<(), Trouble>| match done {
        Ok(()) => {
            println!("done");
            glib::ExitCode::SUCCESS
        }
        Err(why) => {
            println!("{}: {}", why.name, why.message);
            glib::ExitCode::FAILURE
        }
    };
    let unknown = |name: &str| {
        println!("NotFoundError: {name} is not among the devices.");
        glib::ExitCode::FAILURE
    };
    match words.as_slice() {
        ["now"] => {
            let now = context.block_on(bluetooth::now());
            println!("{:#}", now.unwrap_or_default());
            glib::ExitCode::SUCCESS
        }
        ["follow"] => {
            let _following = bluetooth::follow(|now| println!("{}", now.unwrap_or_default()));
            glib::MainLoop::new(Some(&context), false).run();
            glib::ExitCode::SUCCESS
        }
        ["search"] => {
            // The search ends with the process that asked, so this one stays for it.
            let began = context.block_on(bluetooth::search());
            if began.is_ok() {
                context.block_on(glib::timeout_future_seconds(31));
            }
            done(began)
        }
        ["on"] => done(context.block_on(bluetooth::set(true))),
        ["off"] => done(context.block_on(bluetooth::set(false))),
        ["connect", name, rest @ ..] => {
            let answer = rest.first().map(|word| *word == "yes");
            let Some(id) = context.block_on(named(name)) else {
                return unknown(name);
            };
            let said = Rc::new(Cell::new(false));
            let _following = bluetooth::follow({
                let said = said.clone();
                move |now| {
                    let pairing = &now.unwrap_or_default()["pairing"];
                    if pairing.is_null() || said.replace(true) {
                        return;
                    }
                    println!("asked: {pairing}");
                    if let Some(yes) = answer {
                        glib::spawn_future_local(async move {
                            let answered = bluetooth::answer(yes).await;
                            println!("answered {}: {answered:?}", if yes { "yes" } else { "no" });
                        });
                    }
                }
            });
            let began = std::time::Instant::now();
            let connected = context.block_on(bluetooth::connect(&id));
            println!("after {:.1} s", began.elapsed().as_secs_f32());
            done(connected)
        }
        ["disconnect", name] => match context.block_on(named(name)) {
            Some(id) => done(context.block_on(bluetooth::disconnect(&id))),
            None => unknown(name),
        },
        ["forget", name] => match context.block_on(named(name)) {
            Some(id) => done(context.block_on(bluetooth::forget(&id))),
            None => unknown(name),
        },
        _ => {
            eprintln!(
                "usage: bluetooth now | follow | search | on | off | connect <name> [yes|no] | disconnect <name> | forget <name>"
            );
            glib::ExitCode::FAILURE
        }
    }
}
