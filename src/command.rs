//! A command of the terminal shown as an app: `"command": "btop"` in its
//! manifest. The app is a window with a terminal in it that runs the
//! command, as the person's own shell would run it.
//!
//! A person makes such an app for themselves, of a command they typed, so
//! it runs as a terminal they opened does: with their files, the network
//! and the right to ask for an administrator's password. That is why no
//! one else's app may be one: [`crate::install`] refuses the line, and
//! only the desktop's own Commands app writes it ([`crate::commands`]).
use crate::{look, prompt::Notice, sidebar, site};
use gtk::{gdk, gio, glib, prelude::*};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    os::unix::process::ExitStatusExt,
    path::Path,
    process::ExitStatus,
    rc::Rc,
    time::{Duration, Instant},
};
use vte4::{Terminal, prelude::*};

/// What the folder of such an app is named with first. A manifest in any
/// other folder names no command, whatever it says.
pub const START: &str = "cmd-";
/// The longest command, in bytes.
const LONGEST: usize = 2000;
/// A command that ends well sooner than this had something to say and no
/// screen of its own: its window stays, so what it wrote can be read.
const QUICK: Duration = Duration::from_secs(2);
/// How much of the look's ground shows where there is glass behind it. A
/// little more than a page's `--glass-tint`, which is 0.56: a terminal is
/// all small type, and a bright picture behind it made that hard to read.
const TINT: f64 = 0.7;

/// A command as a manifest may give it: one line, not too long.
pub fn line(text: &str) -> Option<String> {
    let text = text.trim();
    let fits = !text.is_empty() && text.len() <= LONGEST && !text.chars().any(char::is_control);
    fits.then(|| text.to_owned())
}

/// A manifest's `"command"`, if the app's folder is named as the desktop
/// names the folder of a command.
pub fn read(id: &str, file: &Value) -> Option<String> {
    let ours = id.starts_with(START);
    file["command"].as_str().filter(|_| ours).and_then(line)
}

/// The program a command starts: its first word that is not a setting
/// given before it or `sudo`. Only a plain name, or a plain path to one.
pub fn program(command: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._+-/".contains(c);
    let setting = |word: &&str| {
        let name = word.split_once('=').map(|(name, _)| name);
        name.is_some_and(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let mut words = command.split_whitespace().skip_while(setting);
    let word = words.find(|word| *word != "sudo")?;
    let named = word.rsplit('/').next().is_some_and(|name| {
        !name.is_empty() && !name.starts_with('-') && name.chars().any(char::is_alphanumeric)
    });
    (named && word.chars().all(plain)).then_some(word)
}

/// What a program is called by itself, without the folders before it.
pub fn bare(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

/// What the window says when its command is over, or nothing when the
/// window is over with it: a program with a screen of its own that the
/// person left.
fn over(name: &str, command: &str, code: Option<i32>, quick: bool) -> Option<String> {
    let word = program(command).map_or("the command", bare);
    let again = "Press Enter to run it again.";
    Some(match code {
        Some(0) if !quick => return None,
        Some(0) => format!("{name} is done. {again}"),
        Some(127) => {
            format!("Your shell did not find {word}. Check that it is installed. {again}")
        }
        Some(126) => format!("{word} is not a program this account may run."),
        Some(code) => format!("{name} ended with an error ({code}). {again}"),
        None => format!("{name} was stopped. {again}"),
    })
}

/// One command that runs in its window.
struct Run {
    application: gtk::Application,
    term: Terminal,
    notice: Notice,
    name: String,
    command: String,
    since: Cell<Instant>,
    runs: Cell<bool>,
}

impl Run {
    /// Starts the command, in the person's home and through their shell,
    /// so it is found and set up as it is in a terminal they opened.
    fn start(self: &Rc<Self>) {
        let shell = std::env::var("SHELL").ok();
        let shell = shell.filter(|shell| Path::new(shell).is_absolute());
        let shell = shell.unwrap_or_else(|| "/bin/sh".into());
        let home = glib::home_dir();
        self.notice.hide();
        self.term.reset(true, true);
        self.since.set(Instant::now());
        self.runs.set(true);
        let run = Rc::downgrade(self);
        self.term.spawn_async(
            vte4::PtyFlags::DEFAULT,
            home.to_str(),
            // What this window was told about drawing is not the command's.
            &[
                "/usr/bin/env",
                "-u",
                "GDK_BACKEND",
                "-u",
                "GSK_RENDERER",
                &shell,
                "-i",
                "-c",
                &self.command,
            ],
            &["COLORTERM=truecolor"],
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            gio::Cancellable::NONE,
            move |started| {
                if let (Err(error), Some(run)) = (started, run.upgrade()) {
                    eprintln!("command: could not start: {error}");
                    run.runs.set(false);
                    let words = format!("{} could not be started: {error}", run.name);
                    run.notice.show(&words, None);
                }
            },
        );
    }

    fn ended(&self, status: i32) {
        if !self.runs.replace(false) {
            return;
        }
        let code = ExitStatus::from_raw(status).code();
        let quick = self.since.get().elapsed() < QUICK;
        match over(&self.name, &self.command, code, quick) {
            Some(words) => self.notice.show(&words, None),
            None => self.application.quit(),
        }
    }

    fn open(application: &gtk::Application, name: &str, command: &str) -> Rc<Run> {
        // The compositor draws a tile's frame and decides its size.
        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .decorated(false)
            .title(name)
            .build();
        let theme = look::worn();
        let look::Colour(red, green, blue, _) = theme.ground;
        let shows = if theme.glass { TINT } else { 1.0 };
        let style = gtk::CssProvider::new();
        style.load_from_string(&format!(
            "window.clbr-command {{ background: rgba({red}, {green}, {blue}, {shows}); }}
             window.clbr-command vte-terminal {{ background: none; padding: 10px 12px; }}"
        ));
        gtk::style_context_add_provider_for_display(
            &gtk::prelude::WidgetExt::display(&window),
            &style,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        window.add_css_class("clbr-command");

        let term = Terminal::new();
        term.set_hexpand(true);
        term.set_vexpand(true);
        term.set_scrollback_lines(10000);
        term.set_audible_bell(false);
        term.set_clear_background(false);
        term.set_scroll_on_keystroke(true);
        term.set_font(Some(&gtk::pango::FontDescription::from_string(
            "monospace 11",
        )));
        sidebar::dress(&term);
        let notice = Notice::new(|_| {}, {
            let term = term.downgrade();
            move || {
                if let Some(term) = term.upgrade() {
                    term.grab_focus();
                }
            }
        });
        let run = Rc::new(Run {
            application: application.clone(),
            term: term.clone(),
            notice,
            name: name.to_owned(),
            command: command.to_owned(),
            since: Cell::new(Instant::now()),
            runs: Cell::new(false),
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let run = Rc::downgrade(&run);
            move |_, key, _, mods| {
                let Some(run) = run.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let chord = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
                match key.to_lower() {
                    gdk::Key::c if mods.contains(chord) => {
                        run.term.copy_clipboard_format(vte4::Format::Text)
                    }
                    gdk::Key::v if mods.contains(chord) => run.term.paste_clipboard(),
                    gdk::Key::Return | gdk::Key::KP_Enter if !run.runs.get() => run.start(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        term.add_controller(keys);
        term.connect_child_exited({
            let run = Rc::downgrade(&run);
            move |_, status| {
                if let Some(run) = run.upgrade() {
                    run.ended(status);
                }
            }
        });
        let over = gtk::Overlay::new();
        over.set_child(Some(&term));
        over.add_overlay(run.notice.widget());
        window.set_child(Some(&over));
        window.present();
        term.grab_focus();
        run.start();
        run
    }
}

/// Runs a command as an app, until its window is closed or the command is
/// over. Started again while it runs, it comes to the front.
pub fn run(id: &str, name: &str, command: &str) -> glib::ExitCode {
    let application = gtk::Application::builder()
        .application_id(format!("dev.colibrium.app.{id}"))
        .build();
    let (name, command) = (name.to_owned(), command.to_owned());
    let running: RefCell<Option<Rc<Run>>> = RefCell::default();
    application.connect_activate(move |application| {
        if let Some(window) = application.windows().first() {
            window.present();
            let ours = std::process::id();
            return site::front(move |pid| pid == ours, 0);
        }
        running.replace(Some(Run::open(application, &name, &command)));
    });
    application.run_with_args::<&str>(&[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_manifest_names_a_command_only_in_a_folder_named_for_one() {
        let file = json!({ "command": "  btop --utf-force " });
        assert_eq!(read("cmd-btop", &file), Some("btop --utf-force".into()));
        assert_eq!(read("btop", &file), None);
        assert_eq!(read("site-btop", &file), None);
        for odd in [
            json!(""),
            json!("  "),
            json!("one\ntwo"),
            json!("bell\u{7}"),
            json!(7),
            json!(null),
            json!(["btop"]),
            json!("a".repeat(LONGEST + 1)),
        ] {
            assert_eq!(read("cmd-odd", &json!({ "command": odd })), None, "{odd}");
        }
        assert!(read("cmd-long", &json!({ "command": "a".repeat(LONGEST) })).is_some());
    }

    #[test]
    fn the_program_is_the_first_word_that_is_one() {
        assert_eq!(program("btop"), Some("btop"));
        assert_eq!(program("  btop --utf-force"), Some("btop"));
        assert_eq!(program("LANG=C TERM=x htop -d 5"), Some("htop"));
        assert_eq!(program("sudo nmtui"), Some("nmtui"));
        assert_eq!(program("/usr/bin/btop"), Some("/usr/bin/btop"));
        assert_eq!(bare("/usr/bin/btop"), "btop");
        assert_eq!(bare("btop"), "btop");
        for none in [
            "",
            "$(reboot)",
            "(a; b)",
            "a;b",
            "`x`",
            "-x",
            "a|b",
            "~/x",
            "\"my program\"",
            "/usr/bin/",
            "sudo",
            "A=1",
            "..",
        ] {
            assert_eq!(program(none), None, "{none}");
        }
    }

    #[test]
    fn a_command_that_ends_says_so_unless_the_person_left_it() {
        let said = |code, quick| over("Btop", "btop -p 1", code, quick);
        assert_eq!(said(Some(0), false), None);
        assert!(said(Some(0), true).unwrap().starts_with("Btop is done."));
        let lost = said(Some(127), true).unwrap();
        assert!(lost.contains("did not find btop."), "{lost}");
        assert!(said(Some(126), true).unwrap().starts_with("btop is not"));
        assert!(said(Some(2), false).unwrap().contains("an error (2)"));
        assert!(said(None, false).unwrap().contains("was stopped"));
        let odd = over("Mine", "(a; b)", Some(127), true).unwrap();
        assert!(odd.contains("did not find the command."), "{odd}");
    }
}
