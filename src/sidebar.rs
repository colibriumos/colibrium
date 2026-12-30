//! A drawer owns its tab strip. App pages get separate WebKit contexts.
//! Only the shipped drawer can select a native component, by id alone.
use crate::{
    access::{self, Icon, Sidebar, State, Store},
    app::{self, Desk, Remedy},
    apps::Apps,
    assistant, dock, hyprland, items, look, place, programs,
    prompt::{Notice, Prompt},
    surface,
};
use gtk::{gdk, gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use vte4::{Terminal, prelude::*};
use webkit6::{LoadEvent, WebView, prelude::*};

pub(crate) fn badge_reader(root: &Path) -> bool {
    place::shared("apps")
        .and_then(|p| p.canonicalize().ok())
        .is_some_and(|p| root == p.join("bar") || root == p.join("drawer"))
}

pub(crate) fn unread(id: &str, store: &Store, apps: &Apps) -> Value {
    // The drawer already has a history stream. Only the bar needs a separate
    // notification count, including when no drawer process exists.
    let bar = id == "bar";
    if bar
        && (store.state("bar", "bar.items") != State::Allowed
            || !items::permitted(store, apps, "drawer"))
    {
        return json!({"notifications": 0});
    }
    counts(store, bar, crate::notes::dir())
}

fn counts(store: &Store, bar: bool, notes: Option<PathBuf>) -> Value {
    let mut value = json!({});
    if bar {
        let count = notes
            .filter(|_| store.state("drawer", "notifications.history") == State::Allowed)
            .map_or(0, |dir| crate::notes::unread(&dir));
        value["notifications"] = count.into();
    }
    value
}

/// What a tab holds: a page of an app, the desktop's terminal, or a
/// program's own window, which the compositor draws under the tabs.
#[derive(Clone, PartialEq)]
enum Shows {
    Page(String),
    Terminal,
    Program,
}

#[derive(Clone, PartialEq)]
struct Tab {
    id: String,
    name: String,
    icon: String,
    root: PathBuf,
    content: Shows,
}

/// How long the sidebar takes to slide in. Its place on the screen is
/// asked for after that.
const SLID: Duration = Duration::from_millis(400);

/// How long a page is waited for to say that its sheet is drawn over a
/// program's window. The window is not moved before that, so it is never
/// seen to go. A page that says nothing is not waited for longer.
const UNCOVERED: Duration = Duration::from_millis(400);

/// A tab for each program the person put in the sidebar that is still
/// installed, under the program's own name and picture.
fn program_tabs(kept: &[String], installed: &[programs::Program]) -> Vec<Tab> {
    let tab = |id: &String| {
        let program = installed.iter().find(|program| &program.id == id)?;
        let picture = programs::picture(&program.icon).and_then(|file| {
            let kind = match file.extension()?.to_str()? {
                "svg" => "image/svg+xml",
                _ => "image/png",
            };
            let data = std::fs::read(&file).ok()?;
            Some(format!("data:{kind};base64,{}", glib::base64_encode(&data)))
        });
        Some(Tab {
            id: id.clone(),
            name: program.name.clone(),
            icon: picture.unwrap_or_else(|| "app-window".into()),
            root: PathBuf::new(),
            content: Shows::Program,
        })
    };
    kept.iter().filter_map(tab).collect()
}

/// A tab for each website or command shown as an app that the person put
/// in the sidebar, under the app's own name and picture. Its window is
/// held the way a program's is. No other kind of app is: one with pages of
/// its own says in its manifest that it has a tab.
fn made_tabs(kept: &[String], apps: &Apps) -> Vec<Tab> {
    let tab = |id: &String| {
        let root = apps.root(id).filter(|_| !apps.ours(id))?;
        let manifest = access::manifest(&root);
        let plain = match (&manifest.site, &manifest.command) {
            (Some(_), _) => "globe",
            (None, Some(_)) => "square-terminal",
            (None, None) => return None,
        };
        let picture = match &manifest.icon {
            Some(Icon::Named(name)) => Some(name.clone()),
            Some(Icon::Own(name)) => crate::items::icon(&root, name),
            None => None,
        };
        Some(Tab {
            id: id.clone(),
            name: manifest.name,
            icon: picture.unwrap_or_else(|| plain.into()),
            root: PathBuf::new(),
            content: Shows::Program,
        })
    };
    kept.iter().filter_map(tab).collect()
}

fn tabs(apps: &Apps, store: &Store) -> Vec<Tab> {
    let mut tabs: Vec<_> = apps
        .roots()
        .into_iter()
        .filter_map(|root| {
            let id = app::id(&root)?;
            let manifest = access::manifest(&root);
            let content = match manifest.sidebar? {
                Sidebar::Terminal => Shows::Terminal,
                Sidebar::Page(path) => Shows::Page(path),
            };
            match &content {
                Shows::Terminal if id != "terminal" || !apps.ours(&id) => return None,
                Shows::Page(path) => {
                    // The drawer's network helper checks each tab's own origin list.
                    if root.is_symlink()
                        || (!apps.ours(&id)
                            && ((manifest.backend.is_none() && !root.join("index.html").is_file())
                                || store.state(&id, access::SIDEBAR) != State::Allowed))
                    {
                        return None;
                    }
                    app::resolve(&root, path)?;
                }
                _ => {}
            }
            let icon = match manifest.icon {
                Some(Icon::Named(name)) => name,
                Some(Icon::Own(name)) => {
                    items::icon(&root, &name).unwrap_or_else(|| "app-window".into())
                }
                None => "app-window".into(),
            };
            Some(Tab {
                id,
                root,
                name: manifest.name,
                icon,
                content,
            })
        })
        .collect();
    tabs.sort_by_key(|tab| !apps.ours(&tab.id));
    tabs
}

struct Page {
    desk: Rc<Desk>,
    widget: gtk::Overlay,
    view: WebView,
}

impl Page {
    fn new(tab: &Tab, path: &str, busy: Rc<Cell<bool>>) -> Self {
        let desk = Desk::new(&tab.root, &tab.id);
        let view = app::view(&desk);
        view.set_background_color(&gdk::RGBA::TRANSPARENT);
        let widget = gtk::Overlay::new();
        widget.set_vexpand(true);
        widget.set_child(Some(&view));
        let prompt = Prompt::new({
            let (desk, view) = (Rc::downgrade(&desk), view.downgrade());
            move |choices| {
                if let Some(desk) = desk.upgrade()
                    && desk.answer(choices.as_deref())
                    && let Some(view) = view.upgrade()
                {
                    view.reload();
                }
            }
        });
        widget.add_overlay(prompt.widget());
        desk.on_question({
            let view = view.downgrade();
            move |card| {
                let Some(view) = view.upgrade() else { return };
                view.set_can_focus(card.is_none());
                if let Some(card) = card {
                    prompt.show(card);
                } else {
                    prompt.hide();
                    view.grab_focus();
                }
            }
        });
        // A tab says what the desktop stopped, as a tile does.
        let notice = Notice::new(
            {
                let (desk, view) = (Rc::downgrade(&desk), view.downgrade());
                move |remedy| match remedy {
                    Remedy::Review => {
                        if let Some(desk) = desk.upgrade() {
                            desk.review();
                        }
                    }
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
        widget.add_overlay(notice.widget());
        desk.on_warning({
            let notice = notice.clone();
            move |text, remedy| notice.show(text, remedy)
        });
        view.connect_web_process_terminated({
            let (notice, name) = (notice.clone(), desk.name());
            move |_, _| notice.show(&format!("{name} stopped working."), Some(Remedy::Reload))
        });
        view.connect_load_changed({
            let desk = desk.clone();
            move |_, event| {
                if event == LoadEvent::Started {
                    desk.begin()
                }
            }
        });
        if assistant::trusted(&tab.root) {
            assistant::attach(&view, busy);
        }
        view.load_uri(&format!("{}{path}", app::address(&tab.id)));
        Self { desk, widget, view }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.desk.end();
    }
}

pub struct Host {
    pub slot: gtk::Box,
    drawer: glib::WeakRef<WebView>,
    apps: Apps,
    store: Store,
    ready: Cell<bool>,
    tabs: RefCell<Vec<Tab>>,
    selected: RefCell<Option<Tab>>,
    page: RefCell<Option<Page>>,
    assistant: RefCell<Option<Page>>,
    chatting: Rc<Cell<bool>>,
    terminal: RefCell<Option<Terminal>>,
    running: Cell<bool>,
    /// The programs the person put in the sidebar, and the file that keeps them.
    programs: RefCell<Vec<String>>,
    kept: Option<PathBuf>,
    /// What the page keeps around the gap: top, right, bottom, left.
    keeps: Rc<Cell<[i32; 4]>>,
    /// Whether a press in the gap goes through to a program now.
    open: Rc<Cell<bool>>,
    /// The windows whose border is off already.
    plain: RefCell<HashSet<String>>,
    /// Where each window was when it was last sent to a gap. One that will
    /// not take the gap's size is not asked over and over.
    sent: RefCell<HashMap<String, (dock::Rect, dock::Rect)>>,
    /// The program whose window lies in the gap now.
    docked: RefCell<Option<String>>,
    /// Whether the sidebar's surface is told of its own size changes.
    pierces: Cell<bool>,
    /// Whether the page shows something of its own over the gap.
    veiled: Cell<bool>,
    /// Whether the sidebar is still sliding in.
    sliding: Cell<bool>,
    again: RefCell<Option<glib::SourceId>>,
    /// Whether the sidebar's edge is being dragged. The program's window
    /// waits out of sight until the edge is let go.
    resizing: Cell<bool>,
    hiding: RefCell<Option<glib::SourceId>>,
    /// What closes the sidebar, kept until the page has covered the window.
    going: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl Host {
    pub fn new(root: &Path, view: &WebView) -> Option<Rc<Self>> {
        let apps = place::shared("apps")?.canonicalize().ok()?;
        if root != apps.join("drawer") {
            return None;
        }
        let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        slot.set_visible(false);
        slot.set_overflow(gtk::Overflow::Hidden);
        let host = Rc::new(Self {
            slot,
            drawer: view.downgrade(),
            apps: Apps::beside(&apps),
            store: Store::user()?,
            ready: Cell::new(false),
            tabs: RefCell::default(),
            selected: RefCell::default(),
            page: RefCell::default(),
            assistant: RefCell::default(),
            chatting: Rc::default(),
            terminal: RefCell::default(),
            running: Cell::new(false),
            programs: RefCell::new(
                place::choice("sidebar-programs")
                    .map(|file| dock::kept(&file))
                    .unwrap_or_default(),
            ),
            kept: place::choice("sidebar-programs"),
            keeps: Rc::default(),
            open: Rc::default(),
            plain: RefCell::default(),
            sent: RefCell::default(),
            docked: RefCell::default(),
            pierces: Cell::new(false),
            veiled: Cell::new(false),
            sliding: Cell::new(false),
            again: RefCell::default(),
            resizing: Cell::new(false),
            hiding: RefCell::default(),
            going: RefCell::default(),
        });
        let content = view.user_content_manager()?;
        content.register_script_message_handler("sidebar", None);
        let weak = Rc::downgrade(&host);
        content.connect_script_message_received(Some("sidebar"), move |_, input| {
            if let Some(host) = weak.upgrade()
                && let Ok(message) = serde_json::from_str::<Value>(&input.to_str())
            {
                if message["ready"] == true {
                    host.ready.set(true);
                    host.refresh();
                    host.sync();
                } else if let Some(id) = message["dock"].as_str() {
                    host.dock(id);
                } else if let Some(id) = message["undock"].as_str() {
                    host.undock(id);
                } else if let Some(on) = message["veil"].as_bool() {
                    host.veil(on);
                } else if message["covered"] == true {
                    host.covered();
                } else {
                    host.show(message);
                }
            }
        });
        let weak = Rc::downgrade(&host);
        view.connect_load_changed(move |_, event| {
            let Some(host) = weak.upgrade() else { return };
            if event == LoadEvent::Started {
                host.ready.set(false);
                host.veiled.set(false);
                host.clear();
                host.tabs.take();
            }
        });
        // A program's window is put away when the sidebar closes, and put
        // back once the sidebar has slid in again.
        let weak = Rc::downgrade(&host);
        view.connect_unmap(move |_| {
            if let Some(host) = weak.upgrade() {
                host.sync();
            }
        });
        let weak = Rc::downgrade(&host);
        view.connect_map(move |_| {
            if let Some(host) = weak.upgrade() {
                host.sliding.set(true);
                host.soon();
            }
        });
        let weak = Rc::downgrade(&host);
        let windows = hyprland::follow_windows(move || {
            if let Some(host) = weak.upgrade()
                && !host.programs.borrow().is_empty()
            {
                host.sync();
            }
        });
        view.connect_destroy(move |_| {
            if let Some(windows) = &windows {
                windows.abort();
            }
        });
        if let Some(dir) = host.apps.theirs() {
            let weak = Rc::downgrade(&host);
            let watch = surface::watch(dir, move || {
                if let Some(host) = weak.upgrade() {
                    host.refresh();
                }
            });
            view.connect_destroy(move |_| {
                watch.cancel();
            });
        }
        if let Some(path) = look::choice()
            && let Some(dir) = path.parent()
        {
            let weak = Rc::downgrade(&host);
            let watch = surface::watch(dir, move || {
                if let Some(host) = weak.upgrade()
                    && let Some(term) = host.terminal.borrow().as_ref()
                {
                    dress(term);
                }
            });
            view.connect_destroy(move |_| {
                watch.cancel();
            });
        }
        Some(host)
    }

    fn tell(&self, script: &str) {
        if let Some(view) = self.drawer.upgrade() {
            view.evaluate_javascript(script, None, None, gio::Cancellable::NONE, |r| {
                if let Err(e) = r {
                    eprintln!("sidebar: {e}");
                }
            });
        }
    }

    pub fn refresh(&self) {
        if !self.ready.get() {
            return;
        }
        let mut list = tabs(&self.apps, &self.store);
        let kept = self.programs.borrow().clone();
        if !kept.is_empty() {
            // In the order the person added them, whichever kind each is.
            let mut held = program_tabs(&kept, &programs::installed());
            held.extend(made_tabs(&kept, &self.apps));
            let place = |tab: &Tab| kept.iter().position(|id| *id == tab.id);
            held.sort_by_key(place);
            list.extend(held);
        }
        if self
            .selected
            .borrow()
            .as_ref()
            .is_some_and(|t| !list.contains(t))
        {
            self.clear();
        }
        if let Some(page) = self.page.borrow().as_ref() {
            page.desk.settle();
        }
        if *self.tabs.borrow() != list {
            let items: Vec<_> = list.iter().map(|t| json!({
                "id": t.id, "name": t.name, "icon": t.icon,
                "terminal": t.content == Shows::Terminal, "program": t.content == Shows::Program
            })).collect();
            self.tabs.replace(list);
            self.tell(&format!("window.setSidebarTabs?.({})", Value::Array(items)));
        }
    }

    fn clear(&self) {
        let previous = self.selected.take();
        let program = previous
            .as_ref()
            .is_some_and(|tab| tab.content == Shows::Program);
        self.slot.set_visible(false);
        if let Some(page) = self.page.take() {
            if previous.is_some_and(|tab| assistant::trusted(&tab.root)) {
                page.widget.set_visible(false);
                self.assistant.replace(Some(page));
            } else {
                self.slot.remove(&page.widget);
            }
        }
        if let Some(term) = self.terminal.borrow().as_ref() {
            term.set_visible(false);
        }
        if program {
            self.sync();
        }
    }

    /// The page shows a list or a menu of its own, or has put it away.
    /// What a tab holds lies over the page: a terminal or another page in
    /// the slot, a program's window in the gap. A press meant for the list
    /// would land on those, so they are put away for as long as it shows.
    /// A shell or a chat in the slot goes on running.
    fn veil(&self, on: bool) {
        self.veiled.set(on);
        let held = self
            .selected
            .borrow()
            .as_ref()
            .map(|tab| tab.content.clone());
        let slot = matches!(held, Some(Shows::Page(_) | Shows::Terminal));
        self.slot.set_visible(slot && !on);
        if slot && !on {
            self.focus();
        }
        self.sync();
    }

    /// The program whose tab shows now, while the sidebar is on screen.
    fn front(&self) -> Option<String> {
        let shown = !self.veiled.get()
            && !self.sliding.get()
            && !self.resizing.get()
            && self.drawer.upgrade().is_some_and(|view| view.is_mapped());
        let selected = self.selected.borrow();
        selected
            .as_ref()
            .filter(|tab| shown && tab.content == Shows::Program)
            .map(|tab| tab.id.clone())
    }

    /// Puts each program's window where it belongs now: the one whose tab
    /// shows into the gap, the others the sidebar holds out of sight. A
    /// window the sidebar never held is left where it is. Run again, it
    /// asks nothing of a window that is in place.
    fn sync(&self) {
        let kept = self.programs.borrow().clone();
        if kept.is_empty() && self.docked.borrow().is_none() {
            return;
        }
        let Some(clients) = hyprland::clients() else {
            return;
        };
        let windows = dock::windows(&clients);
        let start = |pid: u32| {
            let group = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
            dock::start(&group).map(str::to_owned)
        };
        let front = self.front();
        // While the edge is dragged, the window of the tab that shows waits
        // under the sidebar's own fill.
        let parked = self.selected.borrow().as_ref().and_then(|tab| {
            (self.resizing.get() && tab.content == Shows::Program).then(|| tab.id.clone())
        });
        let gap = front.as_ref().or(parked.as_ref()).and_then(|_| {
            let layers = hyprland::layers()?;
            let wide = self.drawer.upgrade().and_then(|view| view.native());
            let wide = wide.and_then(|native| native.surface()).map(|s| s.width());
            let gap = dock::gap(&layers, std::process::id(), self.keeps.get(), wide)?;
            Some((gap, hyprland::showing()?))
        });
        let (mut calls, mut docked) = (Vec::new(), None);
        for id in &kept {
            let Some(window) = dock::choose(&windows, id, start) else {
                continue;
            };
            if parked.as_ref() == Some(id) {
                if let Some((gap, _)) = gap
                    && window.pinned
                {
                    calls.extend(dock::park(window, gap));
                }
                continue;
            }
            let (Some((gap, showing)), true) = (gap, front.as_ref() == Some(id)) else {
                if dock::held(window) {
                    calls.extend(dock::hide(window));
                }
                continue;
            };
            let mut window = window.clone();
            let name = window.address.clone();
            let before = (gap, window.at);
            let mut sent = self.sent.borrow_mut();
            // It was sent to this gap and has not moved since: it will not
            // take the size, and is not asked again.
            if sent.get(&name) == Some(&before) {
                window.at = gap;
            } else if window.at != gap {
                sent.insert(name.clone(), before);
            }
            let plain = !self.plain.borrow_mut().insert(name);
            calls.extend(dock::place(&window, gap, showing, plain));
            docked = Some(id.clone());
        }
        let live: HashSet<&str> = windows.iter().map(|w| w.address.as_str()).collect();
        self.plain
            .borrow_mut()
            .retain(|name| live.contains(name.as_str()));
        self.sent
            .borrow_mut()
            .retain(|name, _| live.contains(name.as_str()));
        if let Err(error) = hyprland::dispatch(&calls) {
            eprintln!("sidebar: could not place a program: {error}");
        }
        self.pierce(docked.is_some());
        if self.docked.replace(docked.clone()) != docked {
            let id = Value::from(docked.unwrap_or_default());
            self.tell(&format!("window.setSidebarProgram?.({id})"));
        }
    }

    /// Looks again once the sidebar has had time to slide in.
    fn soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(SLID, move || {
            if let Some(host) = weak.upgrade() {
                host.again.take();
                host.sliding.set(false);
                host.sync();
                host.hold(false);
            }
        });
        if let Some(old) = self.again.replace(Some(timer)) {
            old.remove();
        }
    }

    /// Tells the page that a program's window is put away for a while, so
    /// its sheet lies over the gap, or that the window is back.
    fn hold(&self, on: bool) {
        self.tell(&format!("window.holdSidebarProgram?.({on})"));
    }

    /// The sidebar's edge is dragged, or let go. A window that followed
    /// the edge would be redrawn by its program at every step, a step
    /// behind. It waits under the sidebar's fill instead, once the page's
    /// sheet lies over the gap, and is put back once, at the size the
    /// sidebar was left at.
    pub fn dragging(self: &Rc<Self>, on: bool) {
        if let Some(timer) = self.hiding.take() {
            timer.remove();
        }
        if !on {
            self.resizing.set(false);
            self.sync();
            return self.hold(false);
        }
        if self.docked.borrow().is_none() {
            return;
        }
        self.hold(true);
        // The page says when its sheet is drawn. One that does not is not
        // waited for long. Until then the window follows the edge.
        self.park(UNCOVERED);
    }

    /// The page has drawn its sheet over the gap, and what it drew has
    /// had time to reach the screen.
    fn covered(self: &Rc<Self>) {
        if self.hiding.borrow().is_some() {
            self.park(Duration::ZERO);
        }
        self.gone();
    }

    /// Moves the window out of the gap after a while, for as long as the
    /// edge is dragged.
    fn park(self: &Rc<Self>, after: Duration) {
        let weak = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(after, move || {
            if let Some(host) = weak.upgrade() {
                host.hiding.take();
                host.resizing.set(true);
                host.sync();
            }
        });
        if let Some(old) = self.hiding.replace(Some(timer)) {
            old.remove();
        }
    }

    /// The sidebar is about to go, and `then` closes it. A program's
    /// window that shows in it is covered by the page first, so the
    /// sidebar slides away whole.
    pub fn leaving(self: &Rc<Self>, then: impl FnOnce() + 'static) {
        if self.docked.borrow().is_none() {
            return then();
        }
        self.hold(true);
        self.going.replace(Some(Box::new(then)));
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(UNCOVERED, move || {
            if let Some(host) = weak.upgrade() {
                host.gone();
            }
        });
    }

    fn gone(&self) {
        let then = self.going.take();
        if let Some(then) = then {
            then();
        }
    }

    /// The sidebar was asked back. One that never went shows its program again.
    pub fn staying(&self) {
        if !self.sliding.get() {
            self.hold(false);
        }
    }

    /// Lets a press in the gap through to the program under it, and keeps
    /// every other press: the tabs, and the frame around the gap, where the
    /// edge that resizes the sidebar is.
    fn pierce(&self, open: bool) {
        // A sidebar that never held a program is left as it was made.
        if !open && !self.pierces.get() {
            return;
        }
        self.open.set(open);
        let surface = self.drawer.upgrade().and_then(|view| view.native());
        let Some(surface) = surface.and_then(|native| native.surface()) else {
            return;
        };
        if !self.pierces.replace(true) {
            // The gap is counted from the edges, so it moves with the size.
            for side in ["width", "height"] {
                let (keeps, open) = (self.keeps.clone(), self.open.clone());
                surface.connect_notify_local(Some(side), move |surface, _| {
                    pierce(surface, keeps.get(), open.get());
                });
            }
        }
        pierce(&surface, self.keeps.get(), open);
    }

    /// Puts a program in the sidebar, at the person's word in the sidebar's
    /// own page. Only a program installed here is taken.
    fn dock(self: &Rc<Self>, id: &str) {
        let mut all = self.programs.borrow().clone();
        let known = all.iter().any(|each| each == id);
        if !known {
            let made = || !made_tabs(&[id.to_owned()], &self.apps).is_empty();
            if all.len() >= dock::MOST || (programs::find(id).is_none() && !made()) {
                return;
            }
            all.push(id.to_owned());
            if let Some(file) = &self.kept
                && dock::keep(file, &all).is_err()
            {
                eprintln!("sidebar: could not keep the list of programs.");
            }
            self.programs.replace(all);
            self.refresh();
        }
        let id = Value::from(id);
        self.tell(&format!("window.pickSidebarTab?.({id})"));
    }

    /// Takes a program out of the sidebar. Its window comes back to the
    /// screen with its border, and the program goes on running.
    fn undock(self: &Rc<Self>, id: &str) {
        let mut all = self.programs.borrow().clone();
        let Some(index) = all.iter().position(|each| each == id) else {
            return;
        };
        let start = |pid: u32| {
            let group = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
            dock::start(&group).map(str::to_owned)
        };
        let windows = hyprland::clients().map(|clients| dock::windows(&clients));
        let window = windows
            .as_deref()
            .and_then(|all| dock::choose(all, id, start));
        if let Some(window) = window.filter(|window| dock::held(window)) {
            let showing = hyprland::showing().unwrap_or(1);
            if let Err(error) = hyprland::dispatch(&dock::release(window, showing)) {
                eprintln!("sidebar: could not give a window back: {error}");
            }
            self.plain.borrow_mut().remove(&window.address);
        }
        all.remove(index);
        if let Some(file) = &self.kept
            && dock::keep(file, &all).is_err()
        {
            eprintln!("sidebar: could not keep the list of programs.");
        }
        self.programs.replace(all);
        self.refresh();
        self.sync();
    }

    fn show(self: &Rc<Self>, message: Value) {
        let tab = self
            .tabs
            .borrow()
            .iter()
            .find(|t| message["app"] == t.id)
            .cloned();
        let Some(tab) = tab else { return self.clear() };
        let margin = |name: &str| message[name].as_i64().unwrap_or(0).clamp(0, 512) as i32;
        self.slot.set_margin_top(margin("top"));
        self.slot.set_margin_bottom(margin("bottom"));
        self.slot.set_margin_start(margin("inset"));
        self.slot.set_margin_end(margin("inset"));
        let right = message["right"]
            .as_i64()
            .map_or(margin("inset"), |_| margin("right"));
        self.keeps
            .set([margin("top"), right, margin("bottom"), margin("inset")]);
        if tab.content == Shows::Program {
            // The compositor draws the program. The slot holds nothing.
            if self.selected.borrow().as_ref() != Some(&tab) {
                self.clear();
                self.selected.replace(Some(tab));
            }
            // While the edge is dragged the window is away, and stays there.
            if self.resizing.get() {
                return;
            }
            return self.sync();
        }
        let restart = message["start"] == true && !self.running();
        if self.selected.borrow().as_ref() == Some(&tab) && !restart {
            if message["focus"] == true {
                self.focus();
            }
            return;
        }
        self.clear();
        match &tab.content {
            Shows::Program => {}
            Shows::Terminal => {
                if self.terminal.borrow().is_none() || restart {
                    self.start();
                }
                self.terminal.borrow().as_ref().unwrap().set_visible(true);
                self.status(self.running());
            }
            Shows::Page(path) => {
                let cached = if assistant::trusted(&tab.root) {
                    self.assistant.take()
                } else {
                    None
                };
                let page = cached.unwrap_or_else(|| {
                    let page = Page::new(&tab, path, self.chatting.clone());
                    self.slot.append(&page.widget);
                    page
                });
                page.widget.set_visible(true);
                self.page.replace(Some(page));
            }
        }
        self.selected.replace(Some(tab));
        self.slot.set_visible(true);
        self.focus();
    }

    pub fn focus(&self) -> bool {
        if !self.slot.is_visible() {
            return false;
        }
        if let Some(page) = self.page.borrow().as_ref() {
            return page.view.grab_focus();
        }
        self.terminal
            .borrow()
            .as_ref()
            .is_some_and(|t| t.grab_focus())
    }

    pub fn key(&self, key: gdk::Key) -> bool {
        if key == gdk::Key::F6 && self.slot.focus_child().is_some() {
            if let Some(view) = self.drawer.upgrade() {
                view.grab_focus();
                self.tell(r#"document.querySelector('header [aria-pressed="true"]')?.focus()"#);
            }
            return true;
        }
        false
    }

    pub fn typing(&self) -> bool {
        self.terminal
            .borrow()
            .as_ref()
            .is_some_and(|t| t.has_focus())
    }

    pub fn keep_alive(&self) -> bool {
        self.running() || self.chatting.get()
    }

    fn running(&self) -> bool {
        self.running.get()
    }

    fn status(&self, running: bool) {
        self.running.set(running);
        self.tell(&format!("window.terminalState?.({running})"));
    }

    fn start(self: &Rc<Self>) {
        if let Some(old) = self.terminal.take() {
            self.slot.remove(&old);
        }
        let term = Terminal::new();
        term.set_vexpand(true);
        term.set_scrollback_lines(10000);
        term.set_audible_bell(false);
        term.add_css_class("sidebar-terminal");
        term.set_clear_background(false);
        term.set_scroll_on_keystroke(true);
        term.set_font(Some(&gtk::pango::FontDescription::from_string(
            "monospace 11",
        )));
        dress(&term);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let term = term.downgrade();
            move |_, key, _, mods| {
                let chord = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
                if mods.contains(chord)
                    && let Some(term) = term.upgrade()
                {
                    match key.to_lower() {
                        gdk::Key::c => term.copy_clipboard_format(vte4::Format::Text),
                        gdk::Key::v => term.paste_clipboard(),
                        _ => return glib::Propagation::Proceed,
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        term.add_controller(keys);
        let weak = Rc::downgrade(self);
        term.connect_child_exited(move |_, _| {
            if let Some(host) = weak.upgrade() {
                host.status(false);
            }
        });
        self.slot.append(&term);
        self.terminal.replace(Some(term.clone()));
        self.running.set(true);

        // The drawer itself has a private network and restricted privileges.
        // Start a normal user shell through the session manager. Neither the
        // command nor its arguments come from a manifest or a web page.
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| Path::new(s).is_absolute())
            .unwrap_or_else(|| "/bin/sh".into());
        let home = glib::home_dir();
        let cwd = format!("--working-directory={}", home.display());
        let weak = Rc::downgrade(self);
        term.spawn_async(
            vte4::PtyFlags::DEFAULT,
            home.to_str(),
            &[
                "/usr/bin/systemd-run",
                "--user",
                "--quiet",
                "--collect",
                "--wait",
                "--pty",
                &cwd,
                "--setenv=TERM=xterm-256color",
                "--setenv=COLORTERM=truecolor",
                "--",
                &shell,
                "-i",
            ],
            &[],
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            gio::Cancellable::NONE,
            move |result| {
                if let Err(error) = result {
                    eprintln!("Could not start the terminal: {error}");
                    if let Some(host) = weak.upgrade() {
                        host.status(false);
                    }
                }
            },
        );
    }
}

/// Sets where the sidebar's surface takes a press: everywhere, or
/// everywhere but the gap a program shows in.
fn pierce(surface: &gdk::Surface, keeps: [i32; 4], open: bool) {
    if !open {
        return surface.set_input_region(None);
    }
    let (width, height) = (surface.width(), surface.height());
    let whole = gtk::cairo::RectangleInt::new(0, 0, width, height);
    let region = gtk::cairo::Region::create_rectangle(&whole);
    let [top, right, bottom, left] = keeps.map(|kept| kept.clamp(0, 512));
    let left = left.max(dock::CLEAR);
    let gap = gtk::cairo::RectangleInt::new(
        left,
        top,
        (width - left - right).max(0),
        (height - top - bottom).max(0),
    );
    if region.subtract_rectangle(&gap).is_ok() {
        surface.set_input_region(Some(&region));
    }
}

/// Gives a terminal the colours of the look worn now, on a ground the
/// window behind it draws.
pub(crate) fn dress(term: &Terminal) {
    let theme = look::worn();
    let color = |look::Colour(r, g, b, _)| {
        gdk::RGBA::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.)
    };
    term.set_color_foreground(&color(theme.ink));
    term.set_color_background(&gdk::RGBA::TRANSPARENT);
    term.set_color_cursor(Some(&color(theme.accent)));
    term.set_color_cursor_foreground(Some(&color(theme.on_accent)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn counts_follow_access_and_never_include_content() {
        let dir = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        let store = Store::new(dir.join("access"));
        let notes = dir.join("notes");
        crate::notes::post(&notes, None, "Example", "Private", "Note").unwrap();
        let snapshot = |bar| counts(&store, bar, Some(notes.clone()));
        assert!(!badge_reader(&dir.join("bar")));
        assert_eq!(snapshot(true), json!({"notifications":0}));
        store
            .set("drawer", "notifications.history", State::Allowed)
            .unwrap();
        assert_eq!(snapshot(true), json!({"notifications":1}));
        assert_eq!(snapshot(false), json!({}));
        store
            .set("drawer", "notifications.history", State::Denied)
            .unwrap();
        assert_eq!(snapshot(true), json!({"notifications":0}));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_website_or_a_command_among_apps_is_held_like_a_program() {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let theirs = std::env::temp_dir().join(format!("clbr-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&theirs);
        for (id, manifest) in [
            (
                "gmail",
                r#"{"name":"Gmail","site":"https://mail.google.com/"}"#,
            ),
            ("tides", r#"{"name":"Tides"}"#),
            ("cmd-btop", r#"{"name":"Btop","command":"btop"}"#),
            // The line counts only in a folder named for a command.
            ("btop", r#"{"name":"Not it","command":"btop"}"#),
            (
                "assistant",
                r#"{"name":"Not it","site":"https://example.com/"}"#,
            ),
        ] {
            fs::create_dir_all(theirs.join(id)).unwrap();
            fs::write(theirs.join(id).join("app.json"), manifest).unwrap();
            fs::write(theirs.join(id).join("index.html"), "").unwrap();
        }
        let apps = Apps::new(ours, Some(theirs.clone()));
        let kept: Vec<String> = [
            "tides",
            "assistant",
            "gmail",
            "none",
            "btop",
            "cmd-btop",
            "slack.desktop",
        ]
        .iter()
        .map(|id| id.to_string())
        .collect();
        let held = made_tabs(&kept, &apps);
        assert_eq!(held.len(), 2);
        assert_eq!(
            (held[0].id.as_str(), held[0].name.as_str()),
            ("gmail", "Gmail")
        );
        assert!(held[0].content == Shows::Program && held[0].icon == "globe");
        assert_eq!(
            (held[1].id.as_str(), held[1].name.as_str()),
            ("cmd-btop", "Btop")
        );
        assert!(held[1].content == Shows::Program && held[1].icon == "square-terminal");
        fs::remove_dir_all(&theirs).unwrap();
    }

    #[test]
    fn only_shipped_terminal_and_granted_local_pages() {
        let dir = std::env::temp_dir().join(format!("sidebar-{}", std::process::id()));
        let ours = dir.join("system");
        let theirs = dir.join("apps");
        let store = Store::new(dir.join("answers"));
        let apps = Apps::new(ours.clone(), Some(theirs.clone()));
        let root = theirs.join("tides");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("index.html"), "").unwrap();
        let manifest = root.join("app.json");
        fs::write(
            &manifest,
            r#"{"name":"Tides","icon":"waves","sidebar":{"opens":"index.html"}}"#,
        )
        .unwrap();
        assert_eq!(access::manifest(&root).access, [access::SIDEBAR]);
        assert!(tabs(&apps, &store).is_empty());
        for state in [State::Denied, State::Allowed, State::Denied, State::Ask] {
            store.set("tides", access::SIDEBAR, state).unwrap();
            assert_eq!(
                tabs(&apps, &store).len(),
                usize::from(state == State::Allowed)
            );
        }
        store.set("tides", access::SIDEBAR, State::Allowed).unwrap();
        let native = r#"{"sidebar":{"component":"terminal"}}"#;
        fs::write(&manifest, native).unwrap();
        assert!(tabs(&apps, &store).is_empty());
        fs::rename(&root, theirs.join("terminal")).unwrap();
        store
            .set("terminal", access::SIDEBAR, State::Allowed)
            .unwrap();
        assert!(tabs(&apps, &store).is_empty());
        fs::create_dir_all(ours.join("terminal")).unwrap();
        fs::write(ours.join("terminal/app.json"), native).unwrap();
        let list = tabs(&apps, &store);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].root, ours.join("terminal"));
        fs::remove_dir_all(dir).unwrap();
    }
}
