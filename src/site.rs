//! A website as an app. Its folder holds a name, a picture and one line in
//! `app.json`: `"site": "https://…"`. There is no page of its own, so there
//! is no code of an app to hold to anything.
//!
//! What it shows is a stranger's page, as in a browser. So the page gets
//! nothing of the desktop: no module, no message handler, no file, and none
//! of the kinds of access an app may ask for. Its window is drawn by the
//! desktop's own program, which is all that acts for the person here.
//!
//! Each site keeps its sign-in in a folder of its own, apart from every
//! other site and from the browser.
//!
//! Where a link goes is decided as GNOME Web decides it for its web apps. A
//! page of the site itself stays in the window, and so does everything the
//! person did not press: a sign-in that sends the window elsewhere and back
//! goes on working. A link the person presses that leads to another site
//! opens in their browser. A file is saved in their Downloads folder. Each
//! of these is said in the window.
use crate::{app, dock, hyprland, place, programs, prompt::Notice, surface, wrap};
use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};
use webkit6::{
    CookiePersistentStorage, LoadEvent, NavigationPolicyDecision, NavigationType, NetworkSession,
    PolicyDecisionType, PolicyError, ResponsePolicyDecision, WebView, prelude::*,
};

/// The folder each site's sign-in and cache is in, under the desktop's own.
pub const FOLDER: &str = "sites";
/// The longest address a manifest may give.
const LONGEST: usize = 2000;
/// How many other hosts a manifest may call the site's own.
pub(crate) const ALSO: usize = 16;
/// How long a line that needs no answer stays.
const SAID: Duration = Duration::from_secs(6);
/// How many lines a window's notice shows at once.
const SHOWN: usize = 4;
/// How often, and how many times, the browser's window is looked for after
/// a link was handed to it.
const LOOK: (Duration, u32) = (Duration::from_millis(400), 15);

/// What a manifest says of a site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    /// The page the app opens with.
    pub address: String,
    /// Hosts that are the site's own besides its address's: a host a
    /// sign-in is on, when a link to it should stay in the window.
    pub also: Vec<String>,
}

pub(crate) fn hostname(text: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.';
    (1..=253).contains(&text.len())
        && text.bytes().all(plain)
        && !text.starts_with(['.', '-'])
        && !text.ends_with('-')
}

/// The host of a web address, in small letters, and nothing for any other
/// kind of address. Read loosely: an address a page wrote may hold a stray
/// "%".
pub fn host(address: &str) -> Option<String> {
    let loose = glib::UriFlags::PARSE_RELAXED | glib::UriFlags::ENCODED;
    let uri = glib::Uri::parse(address, loose).ok()?;
    let web = matches!(uri.scheme().as_str(), "https" | "http");
    let host = uri.host().filter(|host| web && !host.is_empty())?;
    Some(host.to_ascii_lowercase())
}

/// A manifest's `"site"`, with `"also"` beside it, if it is an address of
/// the web that names no password.
pub fn read(file: &Value) -> Option<Site> {
    let address = file["site"].as_str()?.trim();
    if address.len() > LONGEST || address.chars().any(char::is_control) {
        return None;
    }
    let uri = glib::Uri::parse(address, glib::UriFlags::NONE).ok()?;
    let web = matches!(uri.scheme().as_str(), "https" | "http");
    let named = uri
        .host()
        .is_some_and(|host| hostname(&host.to_ascii_lowercase()));
    if !web || !named || uri.userinfo().is_some_and(|user| !user.is_empty()) {
        return None;
    }
    let also = file["also"].as_array().into_iter().flatten();
    let also = also.filter_map(|host| Some(host.as_str()?.trim().to_ascii_lowercase()));
    Some(Site {
        address: address.to_owned(),
        also: also.filter(|host| hostname(host)).take(ALSO).collect(),
    })
}

/// The hosts that are the site itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    host: String,
    /// The name the site is registered under, such as `google.com` for
    /// `mail.google.com`. A bare number or a name of this computer has none.
    base: Option<String>,
    also: Vec<String>,
}

/// The name a host is registered under. Asked of the library the web
/// engine is built on, which knows where a name such as `github.io` is
/// shared by many people. Its Rust wrapper frees the name before it reads
/// the answer, which points into that name, so the call is made here.
fn base(host: &str) -> Option<String> {
    let name = std::ffi::CString::new(host).ok()?;
    let mut error = std::ptr::null_mut();
    // SAFETY: `name` is a C string that lives until the answer, which
    // points into it, has been copied. An error is freed and nothing read.
    let base = unsafe {
        let found = soup::ffi::soup_tld_get_base_domain(name.as_ptr(), &mut error);
        if !error.is_null() {
            glib::ffi::g_error_free(error);
            return None;
        }
        if found.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr(found).to_str().ok()?.to_owned()
    };
    Some(base).filter(|base| !base.is_empty())
}

impl Scope {
    pub fn new(site: &Site) -> Option<Scope> {
        let host = host(&site.address)?;
        Some(Scope {
            base: base(&host),
            also: site.also.clone(),
            host,
        })
    }

    /// Whether a host is the site's own: the same one, one registered under
    /// the same name, or one the manifest names, with what is under it.
    pub fn holds(&self, host: &str) -> bool {
        let under = |parent: &String| {
            host.strip_suffix(parent.as_str())
                .is_some_and(|rest| rest.ends_with('.'))
        };
        host == self.host
            || (self.base.is_some() && base(host) == self.base)
            || self.also.iter().any(|also| host == also || under(also))
    }
}

/// What is done with an address a page wants to go to.
#[derive(Debug, PartialEq, Eq)]
pub enum Way {
    /// It loads where it was asked for: in the frame, or in a new window of
    /// this app.
    Here,
    /// It goes to the person's browser.
    Browser,
    /// It is not opened. `true` when the person is told.
    Dropped(bool),
}

/// Where an address goes. `new` says the page asked for a new window, and
/// `pressed` that the person pressed a link for it.
pub fn way(scope: &Scope, new: bool, pressed: bool, address: &str) -> Way {
    let kind = address
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match host(address) {
        Some(host) if scope.holds(&host) => Way::Here,
        Some(_) if pressed => Way::Browser,
        // A sign-in sends the window to another site and back, or opens a
        // small window for it. Nobody pressed a link to that site.
        Some(_) => Way::Here,
        // What a page makes for itself.
        None if matches!(kind.as_str(), "about" | "blob" | "data" | "javascript") => Way::Here,
        None => Way::Dropped(pressed || new),
    }
}

/// A file's name as it is kept: one name, no folder in it, not hidden.
pub fn clean(suggested: &str) -> String {
    let odd = |c: char| c == '/' || c == '\\' || c.is_control();
    let name: String = suggested
        .chars()
        .map(|c| if odd(c) { '_' } else { c })
        .collect();
    let name: String = name.trim().chars().take(120).collect();
    match name.as_str() {
        "" | "." | ".." => "download".into(),
        name if name.starts_with('.') => format!("_{name}"),
        name => name.into(),
    }
}

/// A place in the folder that no file has yet: the name, or the name with
/// a number behind it. Nothing is written over.
pub fn free(folder: &Path, name: &str) -> PathBuf {
    let whole = Path::new(name);
    let stem = whole
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let ending = whole.extension().and_then(|ending| ending.to_str());
    let numbered = (2..).map(|n| match ending {
        Some(ending) => format!("{stem} ({n}).{ending}"),
        None => format!("{stem} ({n})"),
    });
    let mut names = std::iter::once(name.to_owned()).chain(numbered);
    let taken = |name: &String| folder.join(name).symlink_metadata().is_ok();
    folder.join(names.find(|name| !taken(name)).expect("a free name"))
}

/// Where one site keeps what it remembers, and what can be fetched again.
pub fn folders(id: &str) -> Option<(PathBuf, PathBuf)> {
    if !app::valid(id) {
        return None;
    }
    Some((
        place::state(FOLDER)?.join(id),
        place::cache(FOLDER)?.join(id),
    ))
}

/// The workspace of a program's window that was used last, from Hyprland's
/// `j/clients` reply. `ours` says whether a process is the program's.
pub fn workspace(clients: &str, ours: impl Fn(u32) -> bool) -> Option<u8> {
    let clients: Value = serde_json::from_str(clients).ok()?;
    let ranked = clients.as_array()?.iter().filter_map(|client| {
        let pid = u32::try_from(client["pid"].as_i64()?).ok()?;
        let place = u8::try_from(client["workspace"]["id"].as_i64()?).ok()?;
        let used = client["focusHistoryID"].as_i64()?;
        (place > 0 && ours(pid)).then_some((used, place))
    });
    ranked.min().map(|(_, place)| place)
}

/// Shows the workspace a program's window is on, once it has one: a link
/// that opened where the person cannot see it looks like a link that did
/// nothing. Looks for a few seconds, for a program that was not running.
pub(crate) fn front(ours: impl Fn(u32) -> bool + 'static, tries: u32) {
    glib::timeout_add_local_once(LOOK.0, move || {
        let found = hyprland::clients().and_then(|clients| workspace(&clients, &ours));
        match found {
            Some(place) => {
                if let Err(error) = hyprland::show(place) {
                    eprintln!("site: could not show the workspace: {error}");
                }
            }
            None if tries > 0 => front(ours, tries - 1),
            None => eprintln!("site: the window was not found, so it was not shown."),
        }
    });
}

/// The service a process runs in.
fn start(pid: u32) -> Option<String> {
    let group = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    wrap::group(&group).map(str::to_owned)
}

/// Hands an address to the person's browser, started as the desktop starts
/// any program: in a service of its own, inside the wrapper. A browser
/// that runs already takes the address and the new start ends. Answers
/// with the browser's name.
fn browse(address: &str) -> Result<String, &'static str> {
    let none = "No browser is set to open links.";
    let chosen = gio::AppInfo::default_for_uri_scheme("https").ok_or(none)?;
    let id = chosen.id().ok_or(none)?.to_string();
    let program = programs::find(&id).ok_or(none)?;
    app::Desk::open_address(&id, address)?;
    front(
        move |pid| start(pid).is_some_and(|unit| dock::of(&unit, &id)),
        LOOK.1,
    );
    Ok(program.name)
}

/// The desktop's line at one window's lower edge, and what it says now.
struct Told {
    notice: Notice,
    turn: Cell<u32>,
    /// What stays until the person sends it away: what was refused or
    /// went wrong.
    waiting: RefCell<Vec<String>>,
    /// What was done for them a moment ago, which goes by itself.
    passing: RefCell<Vec<String>>,
    /// Whether the line is being drawn again, and not sent away.
    drawing: Cell<bool>,
}

impl Told {
    /// Draws the lines again, the newest last. The line shows only so many
    /// at once, so the oldest give way.
    fn draw(&self) {
        let (waiting, passing) = (self.waiting.borrow(), self.passing.borrow());
        let all: Vec<&String> = waiting.iter().chain(passing.iter()).collect();
        self.drawing.set(true);
        self.notice.hide();
        for line in &all[all.len().saturating_sub(SHOWN)..] {
            self.notice.show(line, None);
        }
        self.drawing.set(false);
    }
}

/// One site that runs: its windows, and what they share.
struct Run {
    application: gtk::Application,
    /// What the person calls it.
    name: String,
    scope: Scope,
    told: RefCell<Vec<Rc<Told>>>,
    /// What the page asked of the computer and was told no, each said once.
    refused: RefCell<HashSet<&'static str>>,
    /// Views a page asked for that have no window yet.
    unseen: RefCell<Vec<WebView>>,
}

impl Run {
    /// Says a line in every window of the site. One that `waits` stays
    /// until the person sends it away.
    fn say(&self, words: &str, waits: bool) {
        for told in self.told.borrow().iter() {
            let lines = if waits { &told.waiting } else { &told.passing };
            lines.borrow_mut().retain(|line| line != words);
            lines.borrow_mut().push(words.to_owned());
            told.turn.set(told.turn.get() + 1);
            told.draw();
            let (mine, told) = (told.turn.get(), Rc::downgrade(told));
            glib::timeout_add_local_once(SAID, move || {
                if let Some(told) = told.upgrade()
                    && told.turn.get() == mine
                {
                    told.passing.borrow_mut().clear();
                    told.draw();
                }
            });
        }
    }

    fn browse(&self, address: &str) {
        match browse(address) {
            Ok(browser) => {
                eprintln!("site: a link was handed to the browser.");
                self.say(&format!("Opened in {browser}."), false);
            }
            Err(why) => {
                eprintln!("site: a link was not opened: {why}");
                self.say(why, true);
            }
        }
    }

    /// A page asked for something of the computer. A website gets none of
    /// it yet, and the person is told once what was asked.
    fn refuse(&self, request: &webkit6::PermissionRequest) {
        let asked = match request.type_().name() {
            "WebKitNotificationPermissionRequest" => Some("show notifications"),
            "WebKitUserMediaPermissionRequest" => Some("use the camera or the microphone"),
            "WebKitGeolocationPermissionRequest" => Some("know where you are"),
            "WebKitClipboardPermissionRequest" => Some("read what you copied"),
            "WebKitMediaKeySystemPermissionRequest" => Some("play protected video or music"),
            // What a page asks without the person noticing in a browser.
            _ => None,
        };
        eprintln!("site: refused {}", request.type_().name());
        request.deny();
        if let Some(asked) = asked
            && self.refused.borrow_mut().insert(asked)
        {
            let words = format!(
                "{} asked to {asked}. A website cannot do that in Colibrium yet.",
                self.name
            );
            self.say(&words, true);
        }
    }
}

/// How a view came to be.
#[derive(Clone, Copy, PartialEq)]
enum Made {
    /// The site's first window.
    First,
    /// A window a page opened by itself, as a sign-in does.
    Opened,
    /// A window a link the person pressed asked for.
    Pressed,
}

/// Puts a view in a window of the site's, with the desktop's line over it.
fn window(run: &Rc<Run>, view: &WebView) -> gtk::ApplicationWindow {
    // The compositor draws a tile's frame and decides its size.
    let window = gtk::ApplicationWindow::builder()
        .application(&run.application)
        .decorated(false)
        .title(run.name.as_str())
        .build();
    view.set_background_color(&gtk::gdk::RGBA::new(0.047, 0.047, 0.051, 1.0));
    let notice = Notice::new(|_| {}, {
        let view = view.downgrade();
        move || {
            if let Some(view) = view.upgrade() {
                view.grab_focus();
            }
        }
    });
    let told = Rc::new(Told {
        notice,
        turn: Cell::new(0),
        waiting: RefCell::default(),
        passing: RefCell::default(),
        drawing: Cell::new(false),
    });
    // Sent away by the person, the line has nothing left to say.
    told.notice.widget().connect_visible_notify({
        let told = Rc::downgrade(&told);
        move |bar| {
            if let Some(told) = told.upgrade()
                && !bar.is_visible()
                && !told.drawing.get()
            {
                told.waiting.borrow_mut().clear();
                told.passing.borrow_mut().clear();
            }
        }
    });
    run.told.borrow_mut().push(told.clone());
    // The title names the host whenever the page is not the site's own, so
    // a window that asks for a password says whose page it is.
    let title = {
        let (run, window) = (Rc::downgrade(run), window.downgrade());
        move |view: &WebView| {
            let (Some(run), Some(window)) = (run.upgrade(), window.upgrade()) else {
                return;
            };
            let page = view.title().filter(|title| !title.is_empty());
            let page = page.map_or(run.name.clone(), |title| title.to_string());
            let other = view.uri().and_then(|uri| host(&uri));
            match other.filter(|host| !run.scope.holds(host)) {
                Some(host) => window.set_title(Some(&format!("{host}: {page}"))),
                None => window.set_title(Some(&page)),
            }
        }
    };
    view.connect_title_notify(title.clone());
    view.connect_uri_notify(title);
    window.connect_close_request({
        let (run, told) = (Rc::downgrade(run), Rc::downgrade(&told));
        move |_| {
            if let (Some(run), Some(told)) = (run.upgrade(), told.upgrade()) {
                run.told
                    .borrow_mut()
                    .retain(|each| !Rc::ptr_eq(each, &told));
            }
            glib::Propagation::Proceed
        }
    });
    surface::present_under(&window, view, &[told.notice.widget().upcast_ref()], true);
    view.grab_focus();
    window
}

/// Holds a view to the rules of this module.
fn dress(run: &Rc<Run>, view: &WebView, made: Made) {
    // Whether the view has shown a page yet, and its window once it has one.
    let shown: Rc<Cell<bool>> = Rc::default();
    let frame: Rc<RefCell<Option<gtk::ApplicationWindow>>> = Rc::default();
    let show = {
        let (run, frame) = (Rc::downgrade(run), frame.clone());
        move |view: &WebView| {
            let Some(run) = run.upgrade() else { return };
            if frame.borrow().is_none() {
                run.unseen.borrow_mut().retain(|each| each != view);
                frame.replace(Some(window(&run, view)));
            }
        }
    };
    // Takes the view away: its window if it has one, or its place in line.
    let end = {
        let (run, frame) = (Rc::downgrade(run), frame.clone());
        move |view: &WebView| {
            if let Some(run) = run.upgrade() {
                run.unseen.borrow_mut().retain(|each| each != view);
            }
            if let Some(window) = frame.take() {
                window.close();
            }
        }
    };
    view.connect_decide_policy({
        let (run, shown, end) = (Rc::downgrade(run), shown.clone(), end.clone());
        move |view, decision, kind| {
            let Some(run) = run.upgrade() else {
                return false;
            };
            if kind == PolicyDecisionType::Response {
                // What the engine cannot show is saved. Left alone it is
                // dropped without a word. What the site sends as a file the
                // engine saves by itself.
                let Some(decision) = decision.downcast_ref::<ResponsePolicyDecision>() else {
                    return false;
                };
                if decision.is_mime_type_supported() {
                    return false;
                }
                decision.download();
                return true;
            }
            let action = decision
                .downcast_ref::<NavigationPolicyDecision>()
                .and_then(|decision| decision.navigation_action());
            let Some(action) = action else { return false };
            let Some(to) = action.request().and_then(|request| request.uri()) else {
                return false;
            };
            let new = kind == PolicyDecisionType::NewWindowAction;
            let link = action.navigation_type() == NavigationType::LinkClicked;
            // A window a pressed link asked for has shown nothing yet:
            // wherever it is sent before its first page is where the link
            // led.
            let fresh = made == Made::Pressed && !shown.get() && !new;
            let pressed = (link && action.is_user_gesture()) || fresh;
            match way(&run.scope, new, pressed, &to) {
                Way::Here => false,
                Way::Browser => {
                    decision.ignore();
                    run.browse(&to);
                    if fresh {
                        end(view);
                    }
                    true
                }
                Way::Dropped(said) => {
                    decision.ignore();
                    eprintln!("site: an address that is not of the web was not opened.");
                    if said {
                        run.say(
                            "That link is not a web address, so it was not opened.",
                            true,
                        );
                    }
                    true
                }
            }
        }
    });
    // A page that asks for a window gets one of this app's, tied to the
    // page that asked, as a sign-in in a small window needs.
    view.connect_create({
        let run = Rc::downgrade(run);
        move |view, action| {
            let run = run.upgrade()?;
            let link = action.navigation_type() == NavigationType::LinkClicked;
            let next = WebView::builder().related_view(view).build();
            dress(&run, &next, if link { Made::Pressed } else { Made::Opened });
            run.unseen.borrow_mut().push(next.clone());
            Some(next.upcast())
        }
    });
    // A window a page opened by itself shows as soon as it may. One a link
    // asked for waits for its first page, which may be the browser's.
    view.connect_ready_to_show({
        let show = show.clone();
        move |view| {
            if made == Made::Opened {
                show(view);
            }
        }
    });
    view.connect_load_changed({
        let (shown, show) = (shown.clone(), show.clone());
        move |view, event| {
            if event == LoadEvent::Committed {
                shown.set(true);
                if made != Made::First {
                    show(view);
                }
            }
        }
    });
    view.connect_close(end);
    view.connect_permission_request({
        let run = Rc::downgrade(run);
        move |_, request| {
            match run.upgrade() {
                Some(run) => run.refuse(request),
                None => request.deny(),
            }
            true
        }
    });
    view.connect_load_failed({
        let run = Rc::downgrade(run);
        move |_, _, _, error| {
            // A page that became a download, or that went to the browser,
            // is not a page that failed.
            let ours = error.matches(PolicyError::FrameLoadInterruptedByPolicyChange)
                || error.matches(webkit6::NetworkError::Cancelled);
            if !ours {
                eprintln!("site: a page did not load: {error}");
                if let Some(run) = run.upgrade() {
                    run.say(&format!("The page did not load: {error}"), true);
                }
            }
            ours
        }
    });
    view.connect_load_failed_with_tls_errors({
        let run = Rc::downgrade(run);
        move |_, address, _, _| {
            let host = host(address).unwrap_or_default();
            eprintln!("site: a page was not shown, its certificate is not trusted.");
            if let Some(run) = run.upgrade() {
                let words =
                    format!("{host} could not prove it is {host}, so its page was not opened.");
                run.say(&words, true);
            }
            false
        }
    });
    view.connect_web_process_terminated({
        let run = Rc::downgrade(run);
        move |_, reason| {
            eprintln!("site: the page's process ended: {reason:?}");
            if let Some(run) = run.upgrade() {
                run.say("The page stopped working. Open the app again.", true);
            }
        }
    });
}

/// Saves every file the site sends in the person's Downloads folder, and
/// says so.
fn save(run: &Rc<Run>, session: &NetworkSession) {
    let run = Rc::downgrade(run);
    session.connect_download_started(move |_, download| {
        eprintln!("site: a download began.");
        let failed = Rc::new(Cell::new(false));
        download.connect_decide_destination(|download, suggested| {
            let folder = glib::user_special_dir(glib::UserDirectory::Downloads);
            let folder = folder.or_else(|| Some(glib::home_dir().join("Downloads")));
            let folder = folder.filter(|folder| std::fs::create_dir_all(folder).is_ok());
            let place = folder.map(|folder| free(&folder, &clean(suggested)));
            match place.as_deref().and_then(Path::to_str) {
                Some(place) => {
                    download.set_allow_overwrite(false);
                    download.set_destination(place);
                }
                None => download.cancel(),
            }
            true
        });
        download.connect_failed({
            let (run, failed) = (run.clone(), failed.clone());
            move |_, error| {
                failed.set(true);
                eprintln!("site: a download failed: {error}");
                if let Some(run) = run.upgrade() {
                    run.say(&format!("The file was not saved: {error}"), true);
                }
            }
        });
        download.connect_finished({
            let run = run.clone();
            move |download| {
                if failed.get() {
                    return;
                }
                let place = download
                    .destination()
                    .map(|place| PathBuf::from(place.as_str()));
                let name = place.as_deref().and_then(Path::file_name);
                let name = name.map(|name| name.to_string_lossy().into_owned());
                eprintln!(
                    "site: a download was saved, {} bytes.",
                    download.received_data_length()
                );
                if let Some(run) = run.upgrade() {
                    let name = name.as_deref().unwrap_or("The file");
                    run.say(&format!("Saved {name} in Downloads."), false);
                }
            }
        });
    });
}

/// Runs a site as an app, until its last window is closed. Started again
/// while it runs, it comes to the front.
pub fn run(id: &str, name: &str, site: &Site) -> glib::ExitCode {
    let (Some(scope), Some((kept, cache))) = (Scope::new(site), folders(id)) else {
        eprintln!("site: {id} has no address of the web, or no folder to keep its sign-in in.");
        return glib::ExitCode::FAILURE;
    };
    let application = gtk::Application::builder()
        .application_id(format!("dev.colibrium.app.{id}"))
        .build();
    let (name, address) = (name.to_owned(), site.address.clone());
    // What the windows share lasts as long as the app does: every window
    // only borrows it.
    let running: RefCell<Option<Rc<Run>>> = RefCell::default();
    application.connect_activate(move |application| {
        if let Some(window) = application.windows().first() {
            window.present();
            let ours = std::process::id();
            return front(move |pid| pid == ours, 0);
        }
        for folder in [&kept, &cache] {
            use std::os::unix::fs::PermissionsExt;
            let made = std::fs::create_dir_all(folder);
            let closed = std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700));
            if let Err(error) = made.and(closed) {
                eprintln!("site: no folder for the site's own: {error}");
                return;
            }
        }
        // The site's cookies and storage, apart from every other site's.
        let session = NetworkSession::new(kept.to_str(), cache.to_str());
        if let (Some(cookies), Some(file)) = (
            session.cookie_manager(),
            kept.join("cookies.sqlite").to_str(),
        ) {
            cookies.set_persistent_storage(file, CookiePersistentStorage::Sqlite);
        }
        let run = Rc::new(Run {
            application: application.clone(),
            name: name.clone(),
            scope: scope.clone(),
            told: RefCell::default(),
            refused: RefCell::default(),
            unseen: RefCell::default(),
        });
        save(&run, &session);
        // No content manager of the desktop's, no scheme of the desktop's
        // and no settings of an app's: the view is a browser's and no more.
        let view = WebView::builder().network_session(&session).build();
        dress(&run, &view, Made::First);
        let first = window(&run, &view);
        // The site is over when its first window is, whatever it opened.
        first.connect_close_request({
            let application = application.downgrade();
            move |_| {
                if let Some(application) = application.upgrade() {
                    glib::idle_add_local_once(move || application.quit());
                }
                glib::Propagation::Proceed
            }
        });
        view.load_uri(&address);
        running.replace(Some(run));
    });
    application.run_with_args::<&str>(&[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn site(address: &str, also: &[&str]) -> Site {
        Site {
            address: address.to_owned(),
            also: also.iter().map(|host| host.to_string()).collect(),
        }
    }

    #[test]
    fn a_manifest_names_a_site_only_by_an_address_of_the_web() {
        let read = |address: &str| read(&json!({ "site": address }));
        assert_eq!(
            read("https://mail.google.com/"),
            Some(site("https://mail.google.com/", &[]))
        );
        assert_eq!(
            read(" http://127.0.0.1:8384/x "),
            Some(site("http://127.0.0.1:8384/x", &[]))
        );
        for odd in [
            "",
            "mail.google.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https://user:word@example.com/",
            "https://exa mple.com/",
            "https://example.com/\u{7}x",
        ] {
            assert_eq!(read(odd), None, "{odd:?}");
        }
        assert_eq!(super::read(&json!({ "site": 4 })), None);
        assert_eq!(super::read(&json!({ "name": "Tides" })), None);
    }

    #[test]
    fn other_hosts_of_a_site_are_names_and_not_too_many() {
        let also = json!([
            "Accounts.Google.com",
            "a b",
            "../x",
            7,
            "-x.com",
            "ok.example"
        ]);
        let read = read(&json!({ "site": "https://mail.google.com/", "also": also })).unwrap();
        assert_eq!(read.also, ["accounts.google.com", "ok.example"]);
        let many: Vec<String> = (0..40).map(|n| format!("h{n}.example")).collect();
        let read = super::read(&json!({ "site": "https://a.example/", "also": many })).unwrap();
        assert_eq!(read.also.len(), ALSO);
    }

    #[test]
    fn an_address_gives_its_host_only_when_it_is_of_the_web() {
        assert_eq!(
            host("https://Example.com/?a=${HOME}%h").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            host("http://127.0.0.1:8765/x").as_deref(),
            Some("127.0.0.1")
        );
        for other in [
            "mailto:a@example.com",
            "javascript:alert(1)",
            "about:blank",
            "",
            "x",
        ] {
            assert_eq!(host(other), None, "{other}");
        }
    }

    #[test]
    fn a_sites_own_hosts_are_those_registered_under_its_name() {
        let scope =
            Scope::new(&site("https://mail.google.com/mail/", &["sso.example.org"])).unwrap();
        for own in [
            "mail.google.com",
            "accounts.google.com",
            "google.com",
            "sso.example.org",
            "a.sso.example.org",
        ] {
            assert!(scope.holds(own), "{own}");
        }
        for other in [
            "example.com",
            "google.com.evil.example",
            "notgoogle.com",
            "xsso.example.org",
            "example.org",
        ] {
            assert!(!scope.holds(other), "{other}");
        }
        // A name many people share pages under is nobody's own.
        let pages = Scope::new(&site("https://ada.github.io/", &[])).unwrap();
        assert!(pages.holds("ada.github.io") && !pages.holds("eve.github.io"));
        // A bare number has no name it is registered under: only itself.
        let local = Scope::new(&site("http://127.0.0.1:8765/", &[])).unwrap();
        assert!(local.holds("127.0.0.1") && !local.holds("127.0.0.2"));
    }

    #[test]
    fn a_pressed_link_to_another_site_goes_to_the_browser() {
        let scope = Scope::new(&site("https://mail.google.com/", &[])).unwrap();
        let way = |new, pressed, to| way(&scope, new, pressed, to);
        // The site's own, however it is asked for.
        assert_eq!(way(false, true, "https://mail.google.com/x"), Way::Here);
        assert_eq!(way(true, true, "https://accounts.google.com/"), Way::Here);
        // Another site, pressed.
        assert_eq!(way(false, true, "https://example.com/"), Way::Browser);
        assert_eq!(
            way(true, true, "https://example.com/?a=${HOME}%h"),
            Way::Browser
        );
        // Another site, not pressed: a sign-in on its way.
        assert_eq!(way(false, false, "https://login.example.com/"), Way::Here);
        assert_eq!(way(true, false, "https://login.example.com/"), Way::Here);
        // What a page makes for itself.
        assert_eq!(way(true, false, "about:blank"), Way::Here);
        assert_eq!(
            way(false, false, "blob:https://mail.google.com/1"),
            Way::Here
        );
        // Not of the web: never opened, and said when the person asked.
        assert_eq!(way(false, true, "mailto:a@example.com"), Way::Dropped(true));
        assert_eq!(way(true, false, "tel:1"), Way::Dropped(true));
        assert_eq!(way(false, false, "weird:thing"), Way::Dropped(false));
    }

    #[test]
    fn a_files_name_stays_one_name_in_the_folder() {
        assert_eq!(clean("../../.config/x.sh"), "_.._.._.config_x.sh");
        assert_eq!(clean(".bashrc"), "_.bashrc");
        assert_eq!(clean(" a\nb.pdf "), "a_b.pdf");
        assert_eq!(clean(".."), "download");
        assert_eq!(clean(""), "download");
        assert_eq!(clean(&"x".repeat(400)).len(), 120);
    }

    #[test]
    fn a_file_is_never_written_over() {
        let folder = std::env::temp_dir().join(format!("clbr-site-free-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(free(&folder, "report.pdf"), folder.join("report.pdf"));
        std::fs::write(folder.join("report.pdf"), "").unwrap();
        assert_eq!(free(&folder, "report.pdf"), folder.join("report (2).pdf"));
        std::fs::write(folder.join("report (2).pdf"), "").unwrap();
        assert_eq!(free(&folder, "report.pdf"), folder.join("report (3).pdf"));
        // A link that points nowhere is a name taken too.
        std::os::unix::fs::symlink("/nowhere", folder.join("notes")).unwrap();
        assert_eq!(free(&folder, "notes"), folder.join("notes (2)"));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_window_used_last_names_the_workspace() {
        let clients = json!([
            { "pid": 10, "workspace": { "id": 3 }, "focusHistoryID": 0 },
            { "pid": 20, "workspace": { "id": 5 }, "focusHistoryID": 4 },
            { "pid": 21, "workspace": { "id": 2 }, "focusHistoryID": 1 },
            { "pid": 22, "workspace": { "id": -98 }, "focusHistoryID": 0 },
        ])
        .to_string();
        let browser = |pid: u32| (20..30).contains(&pid);
        assert_eq!(workspace(&clients, browser), Some(2));
        assert_eq!(workspace(&clients, |pid| pid == 22), None);
        assert_eq!(workspace(&clients, |_| false), None);
        assert_eq!(workspace("not a list", |_| true), None);
    }

    #[test]
    fn a_site_keeps_its_own_in_folders_named_for_it() {
        assert_eq!(folders("../x"), None);
        assert_eq!(folders("Gmail"), None);
    }
}
