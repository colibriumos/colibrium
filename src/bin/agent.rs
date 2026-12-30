//! The desktop's agent. It asks the person for their password when the
//! system needs one, and installs and removes software for the desktop's
//! apps once they give it. It shows no page and runs no app's code. Unlike
//! an app's host it keeps the network and may start a program that gains
//! privileges, because pacman needs both.
use colibrium::{apps::Apps, jobs, polkit, secret};
use gtk::{glib, prelude::*};
use std::{cell::RefCell, path::Path};

fn main() -> glib::ExitCode {
    let usage = "usage: agent <folder of apps>";
    let apps = std::env::args().nth(1);
    let apps = apps
        .and_then(|dir| Path::new(&dir).canonicalize().ok())
        .map(|ours| Apps::beside(&ours))
        .expect(usage);
    let application = gtk::Application::builder()
        .application_id("dev.colibrium.agent")
        .build();
    let kept = RefCell::new(None);
    application.connect_activate(move |application| {
        if kept.borrow().is_some() {
            return;
        }
        let card = secret::Card::new(application);
        let expected = polkit::Expected::default();
        let asking = polkit::listen(&card, &expected);
        if let Err(why) = &asking {
            // Without this nothing that needs a password can go ahead, so it is said plainly.
            eprintln!("The desktop cannot ask for passwords: {why}");
        }
        let changing = jobs::listen(apps.clone(), expected);
        // There is no window to keep the agent running, so it holds itself.
        kept.replace(Some((application.hold(), asking, changing)));
    });
    application.run_with_args::<&str>(&[])
}
