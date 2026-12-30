//! Opens one app directory as an ordinary window for the compositor to tile,
//! or as a panel, a bar or a corner over the desktop if its manifest says so.
//! `app <directory> popup <x>` opens the page the app's item in the bar leads
//! to, and `app <directory> refresh` loads, unseen, the page that keeps the
//! item fresh.
//!
//! `app --host <folder of apps>` is the desktop's host. It stays, and shows
//! the popup of any app that asks, so a popup starts no program. Each
//! popup's page still runs in a process of its own. An item's menu is a
//! popup too, told which item was pressed.
use colibrium::{
    access::{self, Store, Surface},
    app::{self, Remedy},
    apps::Apps,
    files, hyprland, items, notes,
    prompt::{Notice, Prompt},
    running, sidebar, surface,
};
use gtk::{gdk, gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::Path,
    rc::Rc,
    time::Duration,
};
use webkit6::{LoadEvent, prelude::*};

/// How long a closed popup or drawer stays ready to reopen, in seconds.
const READY: u32 = 60;

/// How long a page loaded to refresh an item may run.
const REFRESH: u32 = 20;

/// Where this process shows a page of the app.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// The app itself, where its manifest says.
    App(Surface),
    /// A card under the bar, no larger than this, around a point this far from the left.
    Popup((i32, i32), i32),
    /// Nowhere. The page runs for a moment and is stopped.
    Unseen,
}

/// What is on screen for one page of an app, and its line to the desktop.
struct Shown {
    window: gtk::ApplicationWindow,
    /// A popup's place under the bar.
    hung: Option<Rc<surface::Hung>>,
    /// Under a popup, what catches a press anywhere else.
    under: Option<gtk::ApplicationWindow>,
    /// Where the desktop's card and notice show, for a page too small to hold them.
    aside: Option<gtk::ApplicationWindow>,
    /// How a popup is opened and closed, and whether it is open.
    put: Option<(Put, Rc<Cell<bool>>)>,
    /// Tells the page its keys were pressed while it shows, for an app
    /// that asked to be told instead of hidden.
    again: Option<Rc<dyn Fn()>>,
    desk: Rc<app::Desk>,
}

/// Opens a popup, or closes it.
type Put = Rc<dyn Fn(bool)>;

/// How long a popup's card takes to leave before its window goes under
/// everything, a little more than the look gives it. A panel is given the
/// same before it is hidden.
const LEAVE: Duration = Duration::from_millis(140);

/// How often the host looks whether a panel that was told to go has gone,
/// and how many times before it shows the popup anyway.
const TURN: Duration = Duration::from_millis(8);
const TURNS: u32 = 30;

impl Shown {
    /// Hides what shows, and shows what is hidden.
    fn toggle(&self) {
        if let Some((put, open)) = &self.put {
            if let Some(again) = self.again.as_ref().filter(|_| open.get()) {
                return again();
            }
            return put(!open.get());
        }
        match self.window.is_visible() {
            true => self.window.set_visible(false),
            // Shown, not presented: presenting asks the compositor for the
            // keyboard and waits for its answer. A layer gets the keyboard
            // by its own rules.
            false => {
                self.window.set_visible(true);
                if let Some(under) = &self.under {
                    under.set_visible(true);
                }
            }
        }
    }

    /// Takes everything away for good.
    fn end(self) {
        self.desk.end();
        let windows = [self.aside, self.under, Some(self.window)];
        for window in windows.into_iter().flatten() {
            window.destroy();
        }
    }
}

fn main() -> glib::ExitCode {
    surface::before_start();
    let usage = "usage: app <app directory> [popup <x> | refresh], or app --host <folder of apps>";
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `app --open <program>` starts a program for a shortcut, and shows nothing itself.
    if let [flag, program] = args.as_slice()
        && flag == "--open"
    {
        return match app::Desk::run_program(program) {
            Ok(()) => glib::ExitCode::SUCCESS,
            Err(why) => {
                eprintln!("{why}");
                glib::ExitCode::FAILURE
            }
        };
    }
    // `app --kind <app directory>` says whether the app is a website or a
    // command, for the script that starts it: each runs in a service of
    // another kind than an app with pages of its own.
    if let [flag, root] = args.as_slice()
        && flag == "--kind"
    {
        let manifest = access::manifest(Path::new(root));
        let kind = match (manifest.site, manifest.command) {
            (Some(_), _) => "site",
            (None, Some(_)) => "command",
            (None, None) => "app",
        };
        println!("{kind}");
        return glib::ExitCode::SUCCESS;
    }
    // `app --look <address>` looks a website up for the Websites app and
    // writes what it found. It shows nothing.
    if let [flag, address] = args.as_slice()
        && flag == "--look"
    {
        return colibrium::sites::look(address);
    }
    let hosts = args.first().is_some_and(|first| first == "--host");
    if hosts {
        args.remove(0);
    }
    let root = args
        .first()
        .and_then(|dir| Path::new(dir).canonicalize().ok())
        .expect(usage);
    if hosts {
        return host(Apps::beside(&root));
    }
    let id = app::id(&root).expect("app directory names use a-z, 0-9 and -");
    let manifest = access::manifest(&root);
    let part = args.get(1).map(String::as_str);
    // A website is shown by a part of its own, which has no line to the
    // desktop for a page to use.
    if let (Some(site), None) = (&manifest.site, part) {
        return colibrium::site::run(&id, &manifest.name, site);
    }
    // A command is shown in a terminal, which has no page at all.
    if let (Some(command), None) = (&manifest.command, part) {
        return colibrium::command::run(&id, &manifest.name, command);
    }
    // `app <app directory> open <file>` shows the app with a file the
    // person opened. Only an app that came with the desktop is given one.
    let part = match part {
        Some(files::PART) => {
            let given = match Apps::around(&root).ours(&id) {
                true => args.get(2).ok_or_else(|| "No file was named.".to_owned()),
                false => Err("Only the desktop's own apps are opened with a file.".to_owned()),
            };
            files::hand(given.and_then(|file| files::read(Path::new(file), &manifest)));
            None
        }
        part => part,
    };
    let item = manifest.item;
    // The page this process shows, and where.
    let (place, page) = match (part, item) {
        (None, _) => (Place::App(manifest.surface), String::new()),
        (Some("popup"), Some(item)) if item.opens.is_some() => {
            let at = args.get(2).and_then(|at| at.parse().ok()).unwrap_or(0);
            (Place::Popup(item.most, at), item.opens.unwrap_or_default())
        }
        (Some("refresh"), Some(item)) if item.refresh.is_some() => (
            Place::Unseen,
            item.refresh.map(|(page, _)| page).unwrap_or_default(),
        ),
        _ => panic!("{usage}"),
    };
    // A tile opens once for each start. Everything else runs once: starting
    // a panel, bar, corner or popup again shows or hides it.
    let tile = place == Place::App(Surface::Tile);
    let flags = match tile {
        false => gio::ApplicationFlags::empty(),
        true => gio::ApplicationFlags::NON_UNIQUE,
    };
    let name = match part {
        Some(part) => format!("dev.colibrium.app.{id}.{part}"),
        None => format!("dev.colibrium.app.{id}"),
    };
    let application = gtk::Application::builder()
        .application_id(name)
        .flags(flags)
        .build();
    let shown: RefCell<Option<Shown>> = RefCell::default();
    application.connect_activate(move |application| {
        if let Some(shown) = shown.borrow().as_ref() {
            if place != Place::Unseen {
                shown.toggle();
            }
            return;
        }
        // A page that is over takes its process with it.
        let over = {
            let application = application.downgrade();
            move || {
                if let Some(application) = application.upgrade() {
                    application.quit();
                }
            }
        };
        shown.replace(Some(open(
            application,
            &root,
            &id,
            place,
            &page,
            None,
            over,
        )));
    });
    application.run_with_args::<&str>(&[])
}

/// What the desktop's host can be asked on the session bus: an app, which
/// of its item's pages ("opens" or "menu"), how far from the left of the
/// screen, and for a menu the start of the program its item stands for.
const CALLS: &str = r#"<node><interface name="dev.colibrium.Host">
  <method name="Popup">
    <arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="i" direction="in"/><arg type="s" direction="in"/>
  </method>
  <signal name="Turned"/>
</interface></node>"#;

/// The popups the host has loaded, by app, with " menu" after it for a menu.
type Popups = Rc<RefCell<HashMap<String, Shown>>>;

/// A view the host keeps started for the next popup, so that one opens
/// without waiting for a page process. One is enough: the next is started
/// a moment after this one is taken.
type Spare = Rc<RefCell<Option<Ahead>>>;

/// A popup nobody has asked for yet: its window is on screen under
/// everything with nothing to see in it, and its page process is running
/// and has drawn.
struct Ahead {
    window: gtk::ApplicationWindow,
    view: app::Blank,
}

/// How long after a spare view is taken the next is started, in seconds.
/// The popup that took it gets the processor to itself first.
const AFTER: u32 = 3;

/// Starts a spare view if there is none.
fn spare(application: &gtk::Application, kept: &Spare) {
    if kept.borrow().is_some() {
        return;
    }
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .build();
    surface::ahead(&window);
    let view = app::Blank::spare();
    surface::see_through(&window, view.view());
    window.set_child(Some(view.view()));
    window.present();
    kept.replace(Some(Ahead { window, view }));
}

/// The desktop's host. Other programs ask it to show an app's popup, or to
/// hide the one that shows.
fn host(apps: Apps) -> glib::ExitCode {
    let application = gtk::Application::builder()
        .application_id(app::HOST)
        .build();
    let (popups, kept) = (Popups::default(), Spare::default());
    application.connect_startup(move |application| {
        spare(application, &kept);
        colibrium::backend::start(application, apps.clone());
        // Programs ask here for a file to be opened in one of the desktop's apps.
        files::listen(apps.clone());
        // The host starts with the session, so it is the one that gives the
        // person's theme to the compositor and to other programs.
        app::dress();
        app::keep_dressed();
        // The host has no window of its own to keep it running.
        std::mem::forget(application.hold());
        let node = gio::DBusNodeInfo::for_xml(CALLS).expect("expected a valid interface");
        let calls = node
            .lookup_interface(app::HOST_CALLS)
            .expect("expected the interface just described");
        let Some(bus) = application.dbus_connection() else {
            return eprintln!("The desktop's host has no session bus to be asked on.");
        };
        let (application, apps) = (application.downgrade(), apps.clone());
        let (popups, kept) = (popups.clone(), kept.clone());
        let registered = bus
            .register_object(app::HOST_PATH, &calls)
            .method_call(move |bus, _, _, _, method, input, reply| {
                let asked = input.get::<(String, String, i32, String)>();
                let (Some((name, page, at, about)), Some(application), "Popup") =
                    (asked, application.upgrade(), method)
                else {
                    return reply.return_error(gio::IOErrorEnum::NotSupported, "No such call.");
                };
                let show = {
                    let (apps, popups, kept) = (apps.clone(), popups.clone(), kept.clone());
                    move || {
                        let asked = Asked {
                            name: &name,
                            menu: page == "menu",
                            at,
                            about: &about,
                        };
                        match popup(&application, &apps, &popups, &kept, asked) {
                            Ok(()) => reply.return_value(None),
                            Err(why) => reply.return_error(gio::IOErrorEnum::NotFound, why),
                        }
                    }
                };
                // A panel of an app holds the keyboard, and the compositor
                // gives it back to that panel whatever a popup asks. So the
                // panel is told to go, and the popup shows once it has.
                let ours = std::process::id();
                if !hyprland::panel_holds(ours) {
                    return show();
                }
                let _ = bus.emit_signal(None, app::HOST_PATH, app::HOST_CALLS, "Turned", None);
                let (mut show, mut tries) = (Some(show), TURNS);
                glib::timeout_add_local(TURN, move || {
                    tries -= 1;
                    if tries > 0 && hyprland::panel_holds(ours) {
                        return glib::ControlFlow::Continue;
                    }
                    if let Some(show) = show.take() {
                        show();
                    }
                    glib::ControlFlow::Break
                });
            })
            .build();
        if registered.is_err() {
            eprintln!("The desktop's host could not be asked for popups.");
        }
    });
    application.connect_activate(|_| {});
    application.run_with_args::<&str>(&[])
}

/// Which popup the host is asked for.
struct Asked<'a> {
    /// The app.
    name: &'a str,
    /// Its item's menu, and not the page a click opens.
    menu: bool,
    /// How far from the left of the screen the item is.
    at: i32,
    /// For a menu, the start of the program the item stands for.
    about: &'a str,
}

/// Shows a popup of an app under a point, or hides it if it shows. A menu
/// asked for under another item moves there and stays. Only an app whose
/// item the person allowed has one.
fn popup(
    application: &gtk::Application,
    apps: &Apps,
    popups: &Popups,
    kept: &Spare,
    asked: Asked,
) -> Result<(), &'static str> {
    let none = "No item in the bar leads anywhere under that name.";
    let Asked {
        name,
        menu,
        at,
        about,
    } = asked;
    // A page is told nothing but the name of a start the desktop made.
    if !about.is_empty() && !(menu && running::valid(about)) {
        return Err(none);
    }
    let root = Some(name).filter(|name| app::valid(name));
    let root = root.and_then(|name| apps.root(name)?.canonicalize().ok());
    let root = root.filter(|root| app::id(root).as_deref() == Some(name));
    let item = root.as_deref().and_then(|root| access::manifest(root).item);
    let allowed = Store::user().is_some_and(|store| items::permitted(&store, apps, name));
    let (Some(root), Some(item), true) = (root, item, allowed) else {
        return Err(none);
    };
    let page = match menu {
        true => item.menu,
        false => item.opens,
    };
    let page = page.ok_or(none)?;
    let at = at.clamp(0, 20_000);
    let key = match menu {
        true => format!("{name} menu"),
        false => name.to_owned(),
    };
    // A second layer can receive a press before the old one has ever
    // had keyboard focus. Retire its catcher explicitly, even on a quick
    // switch. A press on the same item still toggles its existing card.
    for (other, shown) in popups.borrow().iter() {
        if *other != key
            && let Some((put, _)) = &shown.put
        {
            put(false);
        }
    }
    if let Some(shown) = popups.borrow().get(&key) {
        let closed = shown.put.as_ref().is_some_and(|(_, open)| !open.get());
        // The same menu under another item is another menu to the person.
        let other = shown.desk.press(about);
        if let Some(hung) = shown.hung.as_ref().filter(|_| closed || other) {
            hung.under(at);
        }
        if closed || !other {
            shown.toggle();
        }
        return Ok(());
    }
    // A popup that is over gives back what it held. The host stays.
    let over = {
        let (popups, key) = (Rc::downgrade(popups), key.clone());
        move || {
            let popups = popups.upgrade();
            let gone = popups.and_then(|popups| popups.borrow_mut().remove(&key));
            if let Some(gone) = gone {
                gone.end();
            }
        }
    };
    let place = Place::Popup(item.most, at);
    let ahead = kept.take();
    let shown = open(application, &root, name, place, &page, ahead, over);
    shown.desk.press(about);
    popups.borrow_mut().insert(key, shown);
    let (application, kept) = (application.downgrade(), kept.clone());
    glib::timeout_add_seconds_local_once(AFTER, move || {
        if let Some(application) = application.upgrade() {
            spare(&application, &kept);
        }
    });
    Ok(())
}

/// How much of the top of the screen the bar has, going by the bar that
/// is installed beside this app.
fn bar(root: &Path) -> i32 {
    let beside = Apps::around(root).root("bar");
    match beside.map(|bar| access::manifest(&bar).surface) {
        Some(Surface::Bar(height)) => height,
        _ => 0,
    }
}

/// Puts one page of an app on screen, with everything the desktop does
/// around it. `over` is called when the page is done for good.
fn open(
    application: &gtk::Application,
    root: &Path,
    id: &str,
    place: Place,
    page: &str,
    ahead: Option<Ahead>,
    over: impl Fn() + 'static,
) -> Shown {
    let tile = place == Place::App(Surface::Tile);
    let escapes = matches!(
        place,
        Place::App(Surface::Panel(..) | Surface::Drop(..) | Surface::Drawer) | Place::Popup(..)
    );
    let ends = place == Place::Unseen;
    // The compositor draws a tile's frame and decides its size.
    let (window, ahead) = match ahead {
        Some(Ahead { window, view }) => (window, Some(view)),
        None => {
            let window = gtk::ApplicationWindow::builder()
                .application(application)
                .decorated(false)
                .build();
            (window, None)
        }
    };
    window.set_title(Some(id));
    match place {
        Place::App(Surface::Tile) | Place::Unseen => {}
        Place::App(Surface::Panel(width, height)) => {
            surface::panel(&window, (width, height), false)
        }
        Place::App(Surface::Drop(width, height)) => surface::panel(&window, (width, height), true),
        Place::App(Surface::Bar(height)) => surface::bar(&window, height),
        Place::App(Surface::Drawer) => surface::drawer(&window),
        Place::App(Surface::Corner(width, _)) => surface::corner(&window, width),
        Place::App(Surface::Sign(width, _)) => surface::sign(&window, width),
        // A popup's window is laid out once its view is there to be told.
        Place::Popup(..) => {}
    }
    let desk = app::Desk::new(root, id);
    if let Place::Popup(..) = place {
        desk.on_shape(surface::reach(&window));
    }
    if let Place::App(Surface::Corner(width, most) | Surface::Sign(width, most)) = place {
        desk.on_height(surface::fit(&window, width, most));
    }
    // A view started ahead of time has its page process running already.
    let view = match ahead {
        Some(ahead) => ahead.bind(&desk),
        None => app::view(&desk),
    };
    if let Place::App(Surface::Bar(_)) = place {
        surface::dims(application, &view);
    }
    let sidebar = if place == Place::App(Surface::Drawer) {
        sidebar::Host::new(root, &view)
    } else {
        None
    };
    let again: Option<Rc<dyn Fn()>> = access::manifest(root).again.then(|| {
        let page = view.downgrade();
        Rc::new(move || {
            if let Some(page) = page.upgrade() {
                let told = "dispatchEvent(new CustomEvent('again'))";
                page.evaluate_javascript(told, None, None, gio::Cancellable::NONE, |_| {});
            }
        }) as Rc<dyn Fn()>
    });
    let hung = match place {
        Place::Popup(most, at) => Some(surface::Hung::new(&window, &view, most, bar(root), at)),
        _ => None,
    };
    // A popup has no frame from the compositor, so it draws its own shape.
    let glass = desk.glass() || matches!(place, Place::Popup(..));
    if glass {
        surface::see_through(&window, &view);
    } else {
        // Match the desktop's black until the app paints.
        view.set_background_color(&gdk::RGBA::new(0.047, 0.047, 0.051, 1.0));
    }
    view.bind_property("title", &window, "title")
        .transform_to(|_, title: Option<String>| title.filter(|t| !t.is_empty()))
        .build();

    // The host says what it stopped, so an app never fails without a word.
    let notice = Notice::new(
        {
            let (desk, view) = (desk.clone(), view.downgrade());
            move |remedy| match remedy {
                Remedy::Review => desk.review(),
                Remedy::Reload => {
                    if let Some(view) = view.upgrade() {
                        view.reload();
                    }
                }
            }
        },
        {
            let view = view.downgrade();
            move || {
                if let Some(view) = view.upgrade() {
                    view.grab_focus();
                }
            }
        },
    );
    // The host also asks about access in its own layer, above anything the app draws.
    let prompt = Prompt::new({
        let (desk, view) = (desk.clone(), view.downgrade());
        move |on| {
            // A reviewed answer takes effect from a fresh start of the page.
            if desk.answer(on.as_deref())
                && let Some(view) = view.upgrade()
            {
                view.reload();
            }
        }
    });
    desk.on_question({
        let (prompt, view, bar) = (prompt.clone(), view.downgrade(), notice.widget().clone());
        move |card| {
            // While the card is up, the keyboard stays on it.
            let Some(view) = view.upgrade() else { return };
            view.set_can_focus(card.is_none());
            bar.set_can_focus(card.is_none());
            match card {
                Some(card) => prompt.show(card),
                None => {
                    prompt.hide();
                    view.grab_focus();
                }
            }
        }
    });
    desk.on_warning({
        let notice = notice.clone();
        move |text, remedy| notice.show(text, remedy)
    });
    // A page that runs unseen has nowhere to show a card or a notice.
    // If it is held up, the person gets one notification saying why.
    if place == Place::Unseen {
        let tell = {
            let (app, name) = (id.to_owned(), desk.name());
            move |why: &str| {
                if let Some((dir, notes)) = items::dir().zip(notes::dir()) {
                    items::stuck(&dir, &notes, &app, &name, why);
                }
            }
        };
        desk.on_question({
            let (tell, name) = (tell.clone(), desk.name());
            move |card| {
                if card.is_some() {
                    tell(&format!(
                        "It needs an answer from you first. Open {name} to give it."
                    ));
                }
            }
        });
        desk.on_warning(move |text, _| tell(text));
    }
    view.connect_web_process_terminated({
        let (notice, name) = (notice.clone(), desk.name());
        move |_, _| {
            let text = format!("{name} stopped working.");
            notice.show(&text, Some(Remedy::Reload));
        }
    });
    // The page can close its window. A panel or a popup is hidden and
    // stays ready. A page that ran unseen ends with its process.
    let over: Rc<dyn Fn()> = Rc::new(over);
    let put: Rc<RefCell<Option<Put>>> = Rc::default();
    let leave = {
        let (window, over, put) = (window.downgrade(), over.clone(), put.clone());
        move || {
            let Some(window) = window.upgrade() else {
                return;
            };
            let put = put.borrow().clone();
            match (ends, tile, put) {
                (true, ..) => over(),
                (false, true, _) => window.close(),
                (false, false, Some(put)) => put(false),
                (false, false, None) => window.set_visible(false),
            }
        }
    };
    desk.on_close(leave.clone());
    // A page that holds work that is not saved is told before its tile
    // closes, once, and closes it itself when the person has answered.
    if tile {
        window.connect_close_request({
            let (desk, page) = (desk.clone(), view.downgrade());
            move |_| match (desk.holds(), page.upgrade()) {
                (true, Some(page)) => {
                    let told = "dispatchEvent(new CustomEvent('leave'))";
                    page.evaluate_javascript(told, None, None, gio::Cancellable::NONE, |_| {});
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
    }
    desk.on_keyboard({
        let window = window.downgrade();
        move || window.upgrade().is_some_and(|window| window.is_active())
    });
    // A page loaded to refresh an item gets a moment and no more.
    if place == Place::Unseen {
        let leave = leave.clone();
        glib::timeout_add_seconds_local_once(REFRESH, leave);
    }
    // F6 leaves sidebar content for the tab strip, or focuses a notice.
    // Only a focused native terminal can keep Escape for the running program.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let (notice, card, leave) = (notice.clone(), prompt.widget().clone(), leave.clone());
        let sidebar = sidebar.clone();
        move |_, key, _, _| {
            if let Some(host) = sidebar.as_ref() {
                if host.key(key) {
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape && host.typing() {
                    return glib::Propagation::Proceed;
                }
            }
            let busy = card.is_visible() || notice.widget().focus_child().is_some();
            if key == gdk::Key::Escape && escapes && !busy {
                leave();
                return glib::Propagation::Stop;
            }
            match key == gdk::Key::F6 && notice.focus() {
                true => glib::Propagation::Stop,
                false => glib::Propagation::Proceed,
            }
        }
    });
    window.add_controller(keys);
    // The keyboard goes back to the page each time a panel is shown.
    window.connect_show({
        let view = view.downgrade();
        let sidebar = sidebar.clone();
        move |_| {
            if let Some(host) = sidebar.as_ref() {
                host.refresh();
                if host.focus() {
                    return;
                }
            }
            if let Some(view) = view.upgrade() {
                view.grab_focus();
            }
        }
    });
    // Each page starts by asking about anything still unanswered. What
    // the last page was told or asked goes with it.
    view.connect_load_changed({
        let (desk, notice) = (desk.clone(), notice.clone());
        move |_, event| {
            if event == LoadEvent::Started {
                notice.hide();
                desk.begin();
            }
        }
    });
    // Another window of this app, or System, may change an answer.
    let answers = surface::watch(desk.answers(), {
        let desk = desk.clone();
        let sidebar = sidebar.clone();
        move || {
            desk.settle();
            if let Some(host) = &sidebar {
                host.refresh();
            }
        }
    });

    let weak = view.downgrade();
    let files = surface::watch(root, move || {
        if let Some(view) = weak.upgrade() {
            view.reload();
        }
    });
    let ended = desk.clone();
    window.connect_destroy(move |_| {
        ended.end();
        files.cancel();
        answers.cancel();
    });
    view.load_uri(&format!("{}{page}", app::address(id)));
    // Under a popup, a window that catches a press anywhere else.
    let (mut under, mut shows) = (None, None);
    if let Some(popup) = &hung {
        let catcher = popup.catcher(application, {
            let (leave, card) = (leave.clone(), prompt.widget().clone());
            move || {
                if !card.is_visible() {
                    leave();
                }
            }
        });
        catcher.set_visible(true);
        // A popup closes when the person turns to something else, once it
        // has had the keyboard. The desktop's own card does not count.
        let (leave, card, had) = (leave.clone(), prompt.widget().clone(), Cell::new(false));
        window.connect_is_active_notify(move |window| {
            if window.is_active() {
                had.set(true);
            } else if had.replace(false) && !card.is_visible() {
                leave();
            }
        });
        // Closed, a popup is not hidden. It lies under everything with
        // nothing to see, and is still drawn: a page that is hidden takes a
        // tenth of a second to draw again, and its card would stand still
        // that long before it moves. It stays loaded for a while, so
        // opening it again takes no time. Then it is over.
        let wait: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
        let down: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
        let open = Rc::new(Cell::new(true));
        let set: Put = Rc::new({
            let (under, over, open) = (catcher.downgrade(), over.clone(), open.clone());
            let (notice, desk) = (notice.clone(), desk.clone());
            let (page, hung) = (view.downgrade(), Rc::downgrade(popup));
            move |on| {
                if open.replace(on) == on {
                    return;
                }
                for timer in [&wait, &down] {
                    if let Some(timer) = timer.take() {
                        timer.remove();
                    }
                }
                let (Some(page), Some(hung)) = (page.upgrade(), hung.upgrade()) else {
                    return;
                };
                // The page is told when it goes and when it is back, so its
                // card leaves and arrives each time.
                let away = match on {
                    true => "delete document.documentElement.dataset.away",
                    false => "document.documentElement.dataset.away = ''",
                };
                page.evaluate_javascript(away, None, None, gio::Cancellable::NONE, |_| {});
                hung.keyboard(on);
                if let Some(under) = under.upgrade() {
                    under.set_visible(on);
                }
                if on {
                    hung.over(true);
                    page.grab_focus();
                    return;
                }
                // What the desktop said about a popup goes with it, and
                // is said again if it still holds when the popup returns.
                notice.hide();
                desk.forget();
                let done = down.clone();
                down.replace(Some(glib::timeout_add_local_once(LEAVE, move || {
                    done.take();
                    hung.over(false);
                })));
                let (done, over) = (wait.clone(), over.clone());
                wait.replace(Some(glib::timeout_add_seconds_local_once(
                    READY,
                    move || {
                        done.take();
                        over();
                    },
                )));
            }
        });
        put.replace(Some(set.clone()));
        shows = Some((set, open));
        under = Some(catcher);
    }
    // A panel is told a moment before it goes, as a popup is, so its page
    // can leave the way it came. It is hidden after that, and shown again
    // the next time. One that hangs under the bar has the rest of the
    // screen dimmed while it shows, and a press out there closes it.
    let drawer = place == Place::App(Surface::Drawer);
    if let Place::App(Surface::Panel(..) | Surface::Drop(..) | Surface::Drawer) = place {
        let dim = matches!(place, Place::App(Surface::Drop(..))).then(|| {
            let (leave, card) = (leave.clone(), prompt.widget().clone());
            let dim = surface::dimmer(application, move || {
                if !card.is_visible() {
                    leave();
                }
            });
            surface::dim(&dim, true);
            dim.set_visible(true);
            surface::dim_bar(application, true);
            dim
        });
        let going: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
        let open = Rc::new(Cell::new(true));
        let set: Put = Rc::new({
            let sidebar = sidebar.clone();
            let (window, page, open) = (window.downgrade(), view.downgrade(), open.clone());
            let dim = dim.as_ref().map(|dim| dim.downgrade());
            let application = application.clone();
            move |on| {
                if open.replace(on) == on {
                    return;
                }
                if let Some(timer) = going.take() {
                    timer.remove();
                }
                let (Some(window), Some(page)) = (window.upgrade(), page.upgrade()) else {
                    return;
                };
                // Map or unmap the drawer and change its reserved width in
                // the same commit. Hyprland slides the sheet with the tiles.
                if drawer {
                    // A program's window in the sidebar is covered by its
                    // page first, so the sidebar slides away whole.
                    match (&sidebar, on) {
                        (Some(host), false) => {
                            let (window, open) = (window.downgrade(), open.clone());
                            host.leaving(move || {
                                if !open.get()
                                    && let Some(window) = window.upgrade()
                                {
                                    window.set_visible(false);
                                }
                            });
                        }
                        _ => {
                            window.set_visible(on);
                            if let Some(host) = &sidebar {
                                host.staying();
                            }
                        }
                    }
                    if !on {
                        let (idle, retire) = (going.clone(), over.clone());
                        let sidebar = sidebar.clone();
                        going.replace(Some(glib::timeout_add_seconds_local(READY, move || {
                            if sidebar.as_ref().is_some_and(|host| host.keep_alive()) {
                                return glib::ControlFlow::Continue;
                            }
                            idle.take();
                            retire();
                            glib::ControlFlow::Break
                        })));
                    }
                    return;
                }
                let away = match on {
                    true => "delete document.documentElement.dataset.away",
                    false => "document.documentElement.dataset.away = ''",
                };
                page.evaluate_javascript(away, None, None, gio::Cancellable::NONE, |_| {});
                let Some(dim) = dim.as_ref().and_then(|dim| dim.upgrade()) else {
                    if on {
                        return window.set_visible(true);
                    }
                    let done = going.clone();
                    going.replace(Some(glib::timeout_add_local_once(LEAVE, move || {
                        done.take();
                        window.set_visible(false);
                    })));
                    return;
                };
                // One that hangs under the bar is not hidden when it closes.
                // It lies under everything with nothing to see, as a closed
                // popup does, and is still drawn, so it moves from the
                // first frame when it opens: a page that was hidden takes a
                // tenth of a second to draw again. The dimming comes and
                // goes with the first move of the page, and the keyboard too.
                surface::dim(&dim, on);
                surface::dim_bar(&application, on);
                if on {
                    surface::lie(&window, false);
                }
                surface::keyboard(&window, on);
                if on {
                    page.grab_focus();
                    return;
                }
                let done = going.clone();
                going.replace(Some(glib::timeout_add_local_once(LEAVE, move || {
                    done.take();
                    surface::lie(&window, true);
                    surface::rest(&dim);
                })));
            }
        });
        // A panel holds the keyboard, and a popup under the bar cannot have
        // it while the panel does. The host says when it is about to show
        // one, and the panel goes at once, without the moment it takes to leave.
        if !drawer && let Some(bus) = application.dbus_connection() {
            let (set, panel, plain) = (set.clone(), window.downgrade(), dim.is_none());
            let turned = bus.subscribe_to_signal(
                Some(app::HOST),
                Some(app::HOST_CALLS),
                Some("Turned"),
                Some(app::HOST_PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |_| {
                    set(false);
                    if let Some(panel) = panel.upgrade().filter(|_| plain) {
                        panel.set_visible(false);
                    }
                },
            );
            // Listened for as long as the window is there.
            window.connect_destroy(move |_| {
                let _ = &turned;
            });
        }
        put.replace(Some(set.clone()));
        shows = Some((set, open));
        under = under.or(dim);
    }
    let (bar, card) = (notice.widget().upcast_ref(), prompt.widget().upcast_ref());
    let aside = match place {
        // Too small to hold what the desktop says, which gets a window of its own.
        Place::App(Surface::Bar(_) | Surface::Drawer | Surface::Corner(..) | Surface::Sign(..))
        | Place::Popup(..) => {
            if drawer {
                let grip = sidebar
                    .clone()
                    .map(|host| Rc::new(move |on| host.dragging(on)) as Rc<dyn Fn(bool)>);
                surface::drawer_content(
                    &window,
                    &view,
                    sidebar.as_ref().map(|host| &host.slot),
                    grip,
                );
            } else {
                window.set_child(Some(&view));
            }
            // Shown, not presented: presenting asks the compositor for the
            // keyboard and waits for its answer. A layer gets the keyboard
            // by its own rules.
            window.set_visible(true);
            Some(surface::aside(application, card, bar))
        }
        // Never shown. Nothing is asked, so a call that needs an answer waits out its time.
        Place::Unseen => {
            window.set_child(Some(&view));
            None
        }
        Place::App(_) => {
            surface::present_under(&window, &view, &[bar, card], !glass);
            None
        }
    };
    Shown {
        window,
        hung,
        under,
        aside,
        put: shows,
        again,
        desk,
    }
}
