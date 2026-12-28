//! The screen that covers everything until the person gives their
//! password: when they lock the desktop, and before anyone is logged in.
//! Its page is the desktop's own and comes inside this program, so it can
//! be neither changed nor missing. The page draws; it decides nothing. The
//! password it is given goes to the system's checker, or at a login to the
//! login service, and the page hears only whether it was right.
use crate::{app, background, greetd, hyprland, icons, look, pam, power, surface, wifi};
use gtk::{gio, glib};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};
use webkit6::{
    NetworkSession, URISchemeRequest, UserContentManager, WebContext, WebView, prelude::*,
};

const PAGE: &str = include_str!("../lockscreen/index.html");
const STYLE: &str = include_str!("../lockscreen/lock.css");
const SCRIPT: &str = include_str!("../lockscreen/lock.js");

const SCHEME: &str = "lock";
const ORIGIN: &str = "lock://screen/";

/// The page may load its own files and call this program. Nothing else.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
    font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The longest password taken, in bytes.
const LONGEST: usize = 1024;

/// How often the keyboard layout is read again.
const LAYOUT: Duration = Duration::from_secs(3);

/// What the screen is for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The person's session is locked, and their password opens it again.
    Lock,
    /// Nobody is logged in, and a password starts a session.
    Login,
    /// Only shown, in a window, for working on its look. It checks nothing.
    Shown,
}

/// How a try at the password ended, as the page is told.
#[derive(Debug, PartialEq)]
pub enum Tried {
    Right,
    /// With what the system said about it.
    Wrong(String),
    /// The password could not be checked at all, and why.
    Broken(String),
}

/// What the page reads from the picture of Wi-Fi the desktop keeps: only
/// whether it is on and joined, and how strong. No name of a network is on
/// a screen that anyone walking by can see.
pub fn wifi_seen(wifi: Option<&Value>) -> Value {
    let Some(wifi) = wifi else { return Value::Null };
    let joined = wifi["networks"]
        .as_array()
        .and_then(|networks| networks.iter().find(|network| network["joined"] == true));
    json!({
        "on": wifi["on"] == true,
        "joined": joined.is_some(),
        "strength": joined.and_then(|network| network["strength"].as_f64()).unwrap_or(0.0),
    })
}

/// What the page says after a wrong password: the system's own words, if
/// it had any, are the page's to show beside its own.
pub fn told(tried: &Tried) -> Value {
    match tried {
        Tried::Right => json!({ "ok": true }),
        Tried::Wrong(said) => json!({ "ok": false, "wrong": true, "said": said }),
        Tried::Broken(why) => json!({ "ok": false, "wrong": false, "said": why }),
    }
}

/// One screen's worth of state, shared by the page on every monitor.
pub struct Screen {
    kind: Kind,
    /// Who can be let in: the person whose session this is, or at a login
    /// everyone the system lists.
    people: Vec<String>,
    /// The session a login starts.
    session: String,
    wifi: RefCell<Value>,
    layout: RefCell<Option<String>>,
    /// One try at a time.
    checking: Cell<bool>,
    views: RefCell<Vec<glib::WeakRef<WebView>>>,
    /// Called once the right password was given.
    opened: RefCell<Option<Box<dyn Fn()>>>,
    /// Called when a page says it has drawn.
    drawn: RefCell<Option<Box<dyn Fn()>>>,
    following: RefCell<Option<wifi::Following>>,
}

impl Screen {
    /// `session` is the program a login starts as the person's session.
    pub fn new(kind: Kind, session: &str) -> Rc<Screen> {
        let people = match kind {
            Kind::Login => {
                greetd::people(&std::fs::read_to_string("/etc/passwd").unwrap_or_default())
            }
            _ => vec![glib::user_name().to_string_lossy().into_owned()],
        };
        let screen = Rc::new(Screen {
            kind,
            people,
            session: session.to_owned(),
            wifi: RefCell::new(Value::Null),
            layout: RefCell::new(hyprland::layout_now()),
            checking: Cell::new(false),
            views: RefCell::default(),
            opened: RefCell::default(),
            drawn: RefCell::default(),
            following: RefCell::default(),
        });
        let following = wifi::follow({
            let screen = Rc::downgrade(&screen);
            move |wifi| {
                let Some(screen) = screen.upgrade() else {
                    return;
                };
                let seen = wifi_seen(wifi.as_ref());
                if *screen.wifi.borrow() != seen {
                    screen.wifi.replace(seen);
                    screen.tell();
                }
            }
        });
        screen.following.replace(Some(following));
        glib::timeout_add_local(LAYOUT, {
            let screen = Rc::downgrade(&screen);
            move || {
                let Some(screen) = screen.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let now = hyprland::layout_now();
                if *screen.layout.borrow() != now {
                    screen.layout.replace(now);
                    screen.tell();
                }
                glib::ControlFlow::Continue
            }
        });
        screen
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// The first of the people who can be let in.
    pub fn person(&self) -> Option<&str> {
        self.people.first().map(String::as_str)
    }

    pub fn on_opened(&self, opened: impl Fn() + 'static) {
        self.opened.replace(Some(Box::new(opened)));
    }

    pub fn on_drawn(&self, drawn: impl Fn() + 'static) {
        self.drawn.replace(Some(Box::new(drawn)));
    }

    /// Everything a page shows that is not the time.
    fn state(&self) -> Value {
        let (tries, seconds) = pam::rule_here();
        json!({
            "kind": match self.kind {
                Kind::Lock => "lock",
                Kind::Login => "login",
                Kind::Shown => "shown",
            },
            "people": self.people,
            "layout": *self.layout.borrow(),
            "wifi": *self.wifi.borrow(),
            "rule": { "tries": tries, "minutes": seconds.div_ceil(60) },
        })
    }

    /// Tells every page what changed.
    fn tell(&self) {
        let code = format!(
            "dispatchEvent(new CustomEvent('state', {{ detail: {} }}))",
            self.state()
        );
        self.views.borrow_mut().retain(|view| {
            let Some(view) = view.upgrade() else {
                return false;
            };
            view.evaluate_javascript(&code, None, None, gio::Cancellable::NONE, |_| {});
            true
        });
    }

    /// Checks a password for one of the people, away from the main loop,
    /// and tells `heard` how it ended. A right one opens the screen.
    pub fn check(
        self: &Rc<Self>,
        name: &str,
        password: Vec<u8>,
        heard: impl FnOnce(Tried) + 'static,
    ) {
        let mut password = password;
        let known = self.people.iter().any(|person| person == name);
        let fits = !password.is_empty() && password.len() <= LONGEST;
        if !known || !fits || self.checking.get() {
            password.fill(0);
            let why = match (known, self.checking.get()) {
                (false, _) => "Nobody of that name can log in here.",
                (true, true) => "The last password is still being checked.",
                (true, false) => "That is not a password this computer can check.",
            };
            return heard(Tried::Broken(why.to_owned()));
        }
        self.checking.set(true);
        let (kind, name, session) = (self.kind, name.to_owned(), self.session.clone());
        let screen = self.clone();
        glib::spawn_future_local(async move {
            let checked = gio::spawn_blocking(move || match kind {
                Kind::Lock => match pam::check(&name, password) {
                    pam::Checked::Right => Tried::Right,
                    pam::Checked::Wrong(said) => Tried::Wrong(said),
                },
                Kind::Login => {
                    // The session is a desktop from its first moment, so the
                    // system counts it as the person's screen.
                    let with = ["XDG_SESSION_TYPE=wayland", "XDG_CURRENT_DESKTOP=Hyprland"];
                    match greetd::login_here(&name, password, &[&session], &with) {
                        greetd::Login::Started => Tried::Right,
                        greetd::Login::Wrong(said) => Tried::Wrong(said),
                        greetd::Login::Broken(why) => Tried::Broken(why),
                    }
                }
                Kind::Shown => {
                    let mut password = password;
                    password.fill(0);
                    let only = "This is only a picture of the screen. No password is checked here.";
                    Tried::Broken(only.to_owned())
                }
            })
            .await;
            screen.checking.set(false);
            let tried = checked
                .unwrap_or_else(|_| Tried::Broken("The check stopped before it ended.".to_owned()));
            let right = tried == Tried::Right;
            heard(tried);
            if right && let Some(opened) = screen.opened.borrow().as_ref() {
                opened();
            }
        });
    }

    /// Restarts the computer or switches it off. The system decides whether
    /// that is allowed without a password, as it is for the one person at
    /// the screen.
    fn power(&self, what: &str) -> Result<(), String> {
        let way = power::way(what).filter(|way| power::told(*way).is_some());
        let Some(way) = way else {
            return Err("The screen can restart the computer or switch it off.".to_owned());
        };
        if self.kind == Kind::Shown {
            return Err(
                "This is only a picture of the screen. Nothing is switched off.".to_owned(),
            );
        }
        power::end(way)
    }

    /// The picture behind the screen: the one the person chose, or at a
    /// login the desktop's usual one.
    fn picture() -> Option<PathBuf> {
        let home = std::env::current_exe().ok()?;
        let ours = home.parent()?.join(background::OURS);
        let found = background::pictures(&ours, background::theirs().as_deref());
        let choice = background::choice()?;
        Some(background::chosen(&found, &choice, &ours)?.file.clone())
    }

    /// Answers one of the page's calls.
    fn call(self: &Rc<Self>, name: &str, request: &URISchemeRequest) {
        if request.http_method().as_deref() != Some("POST") {
            return app::refuse(request, 405, "TypeError", "Calls use POST.");
        }
        let body = request
            .http_body()
            .and_then(|body| body.read_bytes(LONGEST + 1, gio::Cancellable::NONE).ok())
            .map(|bytes| bytes.to_vec())
            .unwrap_or_default();
        if let Some(person) = name.strip_prefix("try/") {
            let request = request.clone();
            return self.check(person, body, move |tried| {
                app::answer(&request, told(&tried))
            });
        }
        match name {
            "state" => app::answer(request, self.state()),
            "drawn" => {
                if let Some(drawn) = self.drawn.borrow().as_ref() {
                    drawn();
                }
                app::answer(request, Value::Null)
            }
            "power" => {
                let what = String::from_utf8_lossy(&body);
                match self.power(what.trim()) {
                    Ok(()) => app::answer(request, json!({ "ok": true })),
                    Err(why) => app::answer(request, json!({ "ok": false, "said": why })),
                }
            }
            _ => app::refuse(
                request,
                404,
                "NotFoundError",
                "The screen has no such call.",
            ),
        }
    }
}

fn page(request: &URISchemeRequest, kind: &str, body: &str) {
    app::file(request, kind, POLICY, body.as_bytes().to_vec());
}

/// A view that shows the screen's page.
pub fn view(screen: &Rc<Screen>) -> WebView {
    let context = WebContext::new();
    let security = context.security_manager().unwrap();
    security.register_uri_scheme_as_secure(SCHEME);
    security.register_uri_scheme_as_cors_enabled(SCHEME);
    context.register_uri_scheme(SCHEME, {
        let screen = screen.clone();
        move |request| {
            let path = request
                .uri()
                .filter(|uri| uri.starts_with(ORIGIN))
                .and_then(|_| request.path());
            match path.as_deref() {
                Some("/" | "/index.html") => page(request, "text/html", PAGE),
                Some("/lock.css") => page(request, "text/css", STYLE),
                Some("/lock.js") => page(request, "text/javascript", SCRIPT),
                Some(path) if path == "/desktop.css" || path.starts_with("/desktop.css?") => {
                    let all = format!("{}\n{}\n", look::BASE, app::dressed());
                    app::send(request, 200, "text/css", all.into());
                }
                Some("/geist.woff2") => app::send(request, 200, "font/woff2", app::TYPE.into()),
                Some("/geist-mono.woff2") => {
                    app::send(request, 200, "font/woff2", app::FIGURES.into());
                }
                Some(path) if path.starts_with("/icons/") => {
                    let name = path["/icons/".len()..].strip_suffix(".svg");
                    match name.and_then(icons::picture) {
                        Some(picture) => app::send(request, 200, "image/svg+xml", picture.into()),
                        None => app::refuse(request, 404, "NotFoundError", "No icon of that name."),
                    }
                }
                Some("/picture") => {
                    let request = request.clone();
                    glib::spawn_future_local(async move {
                        let read = gio::spawn_blocking(|| {
                            let file = Screen::picture()?;
                            let kind = app::content_type(&file);
                            Some((kind, std::fs::read(file).ok()?))
                        });
                        match read.await.ok().flatten() {
                            Some((kind, picture)) => app::send(&request, 200, kind, picture),
                            None => app::refuse(&request, 404, "NotFoundError", "No picture."),
                        }
                    });
                }
                Some(path) if path.starts_with("/call/") => {
                    screen.call(&path["/call/".len()..], request);
                }
                _ => {
                    let none = gio::IOErrorEnum::NotFound;
                    request.finish_error(&mut glib::Error::new(none, "Not part of the screen"));
                }
            }
        }
    });
    let view = WebView::builder()
        .web_context(&context)
        .network_session(&NetworkSession::new_ephemeral())
        .user_content_manager(&UserContentManager::new())
        .settings(&surface::settings())
        .default_content_security_policy(POLICY)
        .build();
    surface::guard(&view, |uri| uri == ORIGIN);
    app::follow_look(&view);
    screen.views.borrow_mut().push(view.downgrade());
    view.load_uri(ORIGIN);
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_told_of_wifi_without_any_name() {
        let wifi = json!({ "on": true, "state": "joined", "name": "Home",
            "networks": [
                { "name": "Cafe", "strength": 0.9, "joined": false },
                { "name": "Home", "strength": 0.65, "joined": true }
            ], "known": ["Home"] });
        let seen = wifi_seen(Some(&wifi));
        assert_eq!(
            seen,
            json!({ "on": true, "joined": true, "strength": 0.65 })
        );
        assert!(!seen.to_string().contains("Home"));
        let off = json!({ "on": false, "networks": [] });
        assert_eq!(
            wifi_seen(Some(&off)),
            json!({ "on": false, "joined": false, "strength": 0.0 })
        );
        // A computer with no Wi-Fi shows nothing about it.
        assert_eq!(wifi_seen(None), Value::Null);
    }

    #[test]
    fn a_try_is_told_as_right_wrong_or_broken() {
        assert_eq!(told(&Tried::Right), json!({ "ok": true }));
        assert_eq!(
            told(&Tried::Wrong("Locked.".into())),
            json!({ "ok": false, "wrong": true, "said": "Locked." })
        );
        assert_eq!(
            told(&Tried::Broken("No service.".into())),
            json!({ "ok": false, "wrong": false, "said": "No service." })
        );
    }

    #[test]
    fn the_page_may_load_nothing_from_anywhere_else() {
        assert!(POLICY.starts_with("default-src 'none'"));
        for part in ["http", "data:", "unsafe", "*"] {
            assert!(!POLICY.contains(part), "{part}");
        }
        // The page itself names no other place either.
        for text in [PAGE, STYLE, SCRIPT] {
            assert!(!text.contains("http://") && !text.contains("https://"));
        }
    }
}
