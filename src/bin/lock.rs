//! The screen that covers everything until the person gives their password.
//!
//! `lock` locks this session: the compositor shows nothing else, on any
//! monitor, until the password is given, and keeps it so if this program
//! stops. `lock --login` is the screen before anyone is logged in, started
//! by the login service. `lock --show` puts the page in a window, for
//! working on its look: it checks nothing and locks nothing.
use colibrium::{
    lock::{self, Kind, Screen, Tried},
    prompt, surface,
};
use gtk::{gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use webkit6::prelude::*;

/// How long the page has to say it has drawn before the plain field shows.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long the words take to lift away once the password was right.
const LEAVE: Duration = Duration::from_millis(130);

const LOGIND: &str = "org.freedesktop.login1";

/// The plain fields, one to a monitor, and whether the page has drawn.
#[derive(Default)]
struct Plain {
    fields: RefCell<Vec<gtk::Box>>,
    drawn: Cell<bool>,
}

impl Plain {
    fn show(&self, on: bool) {
        for field in self.fields.borrow().iter() {
            field.set_visible(on);
            if on && let Some(entry) = field.last_child().and_then(|said| said.prev_sibling()) {
                entry.grab_focus();
            }
        }
    }
}

/// A field drawn by the toolkit, for when the page cannot be shown. It
/// asks the same check for the same person, so a fault in the page never
/// keeps anyone out of their own computer.
fn plain(screen: &Rc<Screen>) -> gtk::Box {
    prompt::style();
    let label = |class: &str, text: &str| {
        gtk::Label::builder()
            .label(text)
            .wrap(true)
            .max_width_chars(40)
            .xalign(0.0)
            .css_classes([class])
            .build()
    };
    let name = screen.person().unwrap_or_default().to_owned();
    let title = match screen.kind() {
        Kind::Login => "Log in",
        _ => "This computer is locked",
    };
    let note = format!("Type the password for {name} and press Enter.");
    let entry = gtk::PasswordEntry::new();
    let said = label("said", "");
    said.set_visible(false);
    entry.connect_activate({
        let (screen, said) = (screen.clone(), said.clone());
        move |entry| {
            let typed = entry.text().to_string();
            entry.set_text("");
            if typed.is_empty() {
                return;
            }
            entry.set_sensitive(false);
            let (entry, said) = (entry.clone(), said.clone());
            screen.check(&name, typed.into_bytes(), move |tried| {
                entry.set_sensitive(true);
                entry.grab_focus();
                let text = match tried {
                    Tried::Right => return,
                    Tried::Wrong(system) => format!("That password was not right. {system}"),
                    Tried::Broken(why) => why,
                };
                said.set_text(text.trim());
                said.set_visible(true);
            });
        }
    });
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("clbr-prompt");
    card.set_halign(gtk::Align::Center);
    card.set_valign(gtk::Align::Center);
    card.append(&label("question", title));
    card.append(&label("note", &note));
    card.append(&entry);
    card.append(&said);
    card.set_visible(false);
    card
}

/// Gives a page a while to say it has drawn. If it has not, the plain
/// field shows and the page is stopped, which starts it again.
fn wait(view: &webkit6::WebView, kept: &Rc<Plain>) {
    let (view, kept) = (view.downgrade(), kept.clone());
    glib::timeout_add_local_once(PATIENCE, move || {
        if let Some(view) = view.upgrade().filter(|_| !kept.drawn.get()) {
            kept.show(true);
            view.terminate_web_process();
        }
    });
}

/// One monitor's worth of the screen: the page, and the plain field over
/// it, which shows only if the page does not.
fn face(
    application: &gtk::Application,
    screen: &Rc<Screen>,
    kept: &Rc<Plain>,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .title("Locked")
        .build();
    window.add_css_class("clbr-lock");
    let view = lock::view(screen);
    view.set_background_color(&gdk::RGBA::BLACK);
    let field = plain(screen);
    let over = gtk::Overlay::new();
    over.set_child(Some(&view));
    over.add_overlay(&field);
    window.set_child(Some(&over));
    kept.fields.borrow_mut().push(field);
    // The keyboard goes to the page whenever the window shows.
    window.connect_map({
        let view = view.downgrade();
        move |_| {
            if let Some(view) = view.upgrade() {
                view.grab_focus();
            }
        }
    });
    // A page that stopped is started again, with the plain field meanwhile.
    view.connect_web_process_terminated({
        let kept = kept.clone();
        move |view, _| {
            kept.drawn.set(false);
            kept.show(true);
            view.reload();
            wait(view, &kept);
        }
    });
    wait(&view, kept);
    // A page that no longer answers is stopped, which starts it again.
    view.connect_is_web_process_responsive_notify({
        let kept = kept.clone();
        move |view| {
            if !view.is_web_process_responsive() {
                kept.drawn.set(false);
                kept.show(true);
                view.terminate_web_process();
            }
        }
    });
    view.connect_load_failed({
        let kept = kept.clone();
        move |_, _, _, _| {
            kept.show(true);
            false
        }
    });
    window
}

/// Hears the system say this session is to be unlocked, as
/// `loginctl unlock-session` asks: the way back in for whoever looks after
/// the computer, if the screen itself is at fault. Only the session's own
/// person and the administrator may ask the system for it.
fn released(unlock: impl Fn() + 'static) -> Option<(gio::DBusConnection, gio::SignalSubscription)> {
    let id = std::env::var("XDG_SESSION_ID").ok()?;
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()?;
    let reply = bus.call_sync(
        Some(LOGIND),
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
        "GetSession",
        Some(&(id,).to_variant()),
        Some(glib::VariantTy::new("(o)").ok()?),
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    );
    let path = reply.ok()?.child_value(0).str()?.to_owned();
    let heard = bus.subscribe_to_signal(
        Some(LOGIND),
        Some("org.freedesktop.login1.Session"),
        Some("Unlock"),
        Some(&path),
        None,
        gio::DBusSignalFlags::NONE,
        move |_| unlock(),
    );
    Some((bus, heard))
}

/// Locks the session, with the screen on every monitor.
fn locked(application: &gtk::Application, screen: &Rc<Screen>, kept: &Rc<Plain>) -> bool {
    if !gtk4_session_lock::is_supported() {
        eprintln!("This compositor cannot lock the screen, so nothing was locked.");
        return false;
    }
    let instance = gtk4_session_lock::Instance::new();
    instance.connect_monitor({
        let (application, screen, kept) = (application.downgrade(), screen.clone(), kept.clone());
        move |instance, monitor| {
            if let Some(application) = application.upgrade() {
                let window = face(&application, &screen, &kept);
                instance.assign_window_to_monitor(&window, monitor);
            }
        }
    });
    instance.connect_failed({
        let application = application.downgrade();
        move |_| {
            // Something else holds the lock, so the session is locked already.
            eprintln!("The screen is locked by something else.");
            if let Some(application) = application.upgrade() {
                application.quit();
            }
        }
    });
    instance.connect_unlocked({
        let application = application.downgrade();
        move |_| {
            // The compositor has to hear the unlock before this program
            // goes, or it keeps the session locked with nothing to open it.
            if let Some(display) = gdk::Display::default() {
                display.sync();
            }
            if let Some(application) = application.upgrade() {
                application.quit();
            }
        }
    });
    if !instance.lock() {
        return false;
    }
    let open = {
        let instance = instance.clone();
        move || instance.unlock()
    };
    screen.on_opened({
        let open = open.clone();
        move || {
            glib::timeout_add_local_once(LEAVE, open.clone());
        }
    });
    // Kept for as long as the program runs.
    std::mem::forget(released(open));
    true
}

/// Covers a monitor with the screen, in the session the login service
/// gives the screen before anyone is logged in.
fn covered(
    application: &gtk::Application,
    screen: &Rc<Screen>,
    kept: &Rc<Plain>,
    monitor: &gdk::Monitor,
) {
    let window = face(application, screen, kept);
    window.init_layer_shell();
    window.set_namespace(Some("clbr-login"));
    window.set_layer(Layer::Overlay);
    window.set_monitor(Some(monitor));
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.present();
}

fn main() -> glib::ExitCode {
    surface::before_start();
    let usage = "usage: lock, lock --login or lock --show";
    let mut args = std::env::args().skip(1);
    let kind = match (args.next().as_deref(), args.next()) {
        (None, _) => Kind::Lock,
        (Some("--login"), None) => Kind::Login,
        (Some("--show"), None) => Kind::Shown,
        _ => {
            eprintln!("{usage}");
            return glib::ExitCode::FAILURE;
        }
    };
    // A second lock while one shows has nothing to do. The other two kinds
    // need no session bus, which the login service may not give.
    let flags = match kind {
        Kind::Lock => gio::ApplicationFlags::empty(),
        _ => gio::ApplicationFlags::NON_UNIQUE,
    };
    let application = gtk::Application::builder()
        .application_id("dev.colibrium.lock")
        .flags(flags)
        .build();
    // The session a login starts lies beside this program.
    let session = std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join("session")))
        .map(|session| session.to_string_lossy().into_owned())
        .unwrap_or_default();
    let started = Cell::new(false);
    application.connect_activate(move |application| {
        if started.replace(true) {
            return;
        }
        let style = gtk::CssProvider::new();
        style.load_from_string("window.clbr-lock { background: #000; }");
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &style,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
        }
        let screen = Screen::new(kind, &session);
        let kept = Rc::new(Plain::default());
        screen.on_drawn({
            let kept = kept.clone();
            move || {
                kept.drawn.set(true);
                kept.show(false);
            }
        });
        match kind {
            Kind::Lock => {
                if !locked(application, &screen, &kept) {
                    application.quit();
                }
            }
            Kind::Login => {
                // The right password starts the session once this program has gone.
                screen.on_opened({
                    let application = application.downgrade();
                    move || {
                        let application = application.clone();
                        glib::timeout_add_local_once(LEAVE, move || {
                            if let Some(application) = application.upgrade() {
                                application.quit();
                            }
                        });
                    }
                });
                let monitors = gdk::Display::default().map(|display| display.monitors());
                let monitors = monitors.into_iter().flat_map(|list| {
                    (0..list.n_items()).filter_map(move |index| list.item(index).and_downcast())
                });
                for monitor in monitors.collect::<Vec<gdk::Monitor>>() {
                    covered(application, &screen, &kept, &monitor);
                }
            }
            Kind::Shown => {
                let window = face(application, &screen, &kept);
                window.set_default_size(1280, 720);
                window.present();
            }
        }
        // The screen lives as long as the program.
        std::mem::forget(screen);
    });
    application.run_with_args::<&str>(&[])
}
