//! Tries the desktop's Wi-Fi from a shell, with no page and no card:
//!   wifi now | follow | scan | on | off | leave | forget <name> | join <name>
//! `join` reads the password from its input, so it is never an argument:
//!   echo "the password" | wifi join Home
//! It asks nobody, so it is for a test computer. `CLBR_WIFI_DEVICE` names
//! the card on a computer with more than one.
use colibrium::wifi;
use gtk::glib;
use std::io::{IsTerminal, Read};

fn main() -> glib::ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let context = glib::MainContext::default();
    let done = |done: Result<(), wifi::Trouble>| match done {
        Ok(()) => {
            println!("done");
            glib::ExitCode::SUCCESS
        }
        Err(why) => {
            println!("{}: {}", why.name, why.message);
            glib::ExitCode::FAILURE
        }
    };
    match words.as_slice() {
        ["now"] => {
            let now = context.block_on(wifi::now());
            println!("{:#}", now.unwrap_or_default());
            glib::ExitCode::SUCCESS
        }
        ["follow"] => {
            let _following = wifi::follow(|now| println!("{}", now.unwrap_or_default()));
            glib::MainLoop::new(Some(&context), false).run();
            glib::ExitCode::SUCCESS
        }
        ["scan"] => done(context.block_on(wifi::scan())),
        ["on"] => done(context.block_on(wifi::set(true))),
        ["off"] => done(context.block_on(wifi::set(false))),
        ["leave"] => done(context.block_on(wifi::leave())),
        ["forget", name] => done(context.block_on(wifi::forget(name))),
        ["join", name] => {
            let mut password = String::new();
            if !std::io::stdin().is_terminal() {
                let _ = std::io::stdin().read_to_string(&mut password);
            }
            let password = password.trim_end_matches('\n');
            let wish = wifi::Wish {
                name: (*name).to_owned(),
                password: Some(password.to_owned()).filter(|password| !password.is_empty()),
            };
            let began = std::time::Instant::now();
            let joined = context.block_on(wifi::join(&wish));
            println!("after {:.1} s", began.elapsed().as_secs_f32());
            done(joined)
        }
        _ => {
            eprintln!(
                "usage: wifi now | follow | scan | on | off | leave | forget <name> | join <name>"
            );
            glib::ExitCode::FAILURE
        }
    }
}
