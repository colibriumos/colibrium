//! Gives one app directory its own web view under `app://<id>/`.
//! The view can load that directory and call the desktop, and nothing else.
use crate::{
    access::{self, Refusal, State, Store, Surface, Verdict},
    apps::Apps,
    background, bluetooth, bus, clips, command, commands, displays, files, hyprland, icons, idle,
    items, jobs, keys, look, made, net, notes, packages, place, power, programs, running, site,
    sites, sound, surface, system, wifi, wrap,
};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, HashSet},
    fs,
    io::{ErrorKind, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use webkit6::prelude::WebViewExt;
use webkit6::{
    NetworkProxyMode, NetworkProxySettings, NetworkSession, URISchemeRequest, URISchemeResponse,
    UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime, WebContext,
    WebView, soup,
};

const SCHEME: &str = "app";

/// The page a view shows before it has an app.
const EMPTY: &str = "about:blank";

/// The API module every app can import as `/desktop.js`.
const MODULE: &str = include_str!("desktop.js");

/// Lit, which every app can import as `/lit.js` to build its own elements.
/// The file is Lit 3.3.3's `lit-core.min.js` as its makers publish it.
const LIT: &str = include_str!("lit.js");
/// The desktop's elements, which every app can load as `/kit.js`: the frame
/// of an app, lists and rows, and the questions an app asks.
const KIT: &str = include_str!("kit.js");

/// The picture of the app inside a package is read from under this.
const ICON: &str = "icon/";

/// The picture of an installed program is read from under this.
const PICTURE: &str = "apps/icon/";

/// A small copy of a picture that can go behind everything is read from under this.
const BEHIND: &str = "background/";

/// A small copy of a picture the person copied is read from under this.
const COPIED: &str = "clip/";

/// How often the app's window is asked whether it still has the keyboard,
/// after one of them was put back and the window told to go. The window in
/// use is sent the keys for paste once the keyboard is back with it.
const PASTE: Duration = Duration::from_millis(10);

/// How many times it is asked before the keys are sent anyway.
const PASTES: u32 = 60;

/// Before the package's name, this asks for a picture sized for a row in a list.
const SMALL: &str = "small/";

/// The most apps one search gives back, and the most other packages.
const RESULTS: usize = 40;

/// Said when pacman's lists could not be read.
const UNREAD: &str = "The desktop could not read the list of software.";

/// Asks a page to read the desktop's look again, after the person changed
/// it. The new sheet is fetched beside the old one, which goes when the
/// new one has arrived, so the page is never without a look.
const RELOOK: &str = include_str!("relook.js");

thread_local! {
    /// Every view this process shows, to be told when the look changes.
    static SHOWN: RefCell<Vec<glib::WeakRef<WebView>>> = RefCell::default();
    /// What the theme and the accent add to the look, as last read, and
    /// the watch on the person's choice that keeps it so.
    static DRESSED: RefCell<Option<(String, gio::FileMonitor)>> = RefCell::default();
}

/// What the theme and the accent add to the look now.
pub(crate) fn dressed() -> String {
    let (values, accent) = look::picked_now();
    look::sheet(&values, accent)
}

/// Remembers a view, and from the first one on watches the person's
/// choice of look. When it changes, every page this process shows reads
/// the look again.
pub(crate) fn follow_look(view: &WebView) {
    SHOWN.with_borrow_mut(|shown| {
        shown.retain(|view| view.upgrade().is_some());
        shown.push(view.downgrade());
    });
    let watched = DRESSED.with_borrow(Option::is_some);
    let Some(folder) = look::choice().and_then(|state| Some(state.parent()?.to_owned())) else {
        return;
    };
    if watched || fs::create_dir_all(&folder).is_err() {
        return;
    }
    // Other things are kept in that folder too. Only a change to the look is passed on.
    let watch = surface::watch(&folder, || {
        let now = dressed();
        let changed = DRESSED.with_borrow_mut(|dressed| match dressed {
            Some((before, _)) if *before != now => {
                *before = now;
                true
            }
            _ => false,
        });
        if !changed {
            return;
        }
        let shown: Vec<WebView> =
            SHOWN.with_borrow(|shown| shown.iter().filter_map(glib::WeakRef::upgrade).collect());
        for view in shown {
            view.evaluate_javascript(RELOOK, None, None, gio::Cancellable::NONE, |_| {});
        }
    });
    DRESSED.set(Some((dressed(), watch)));
}

/// Keeps what is not a page in the person's look for as long as this
/// process runs: whenever their choice changes, whoever changed it, the
/// compositor and other programs are given it again. The desktop's host
/// does this, since it runs for the whole session.
pub fn keep_dressed() {
    let Some(folder) = look::choice().and_then(|state| Some(state.parent()?.to_owned())) else {
        return;
    };
    if fs::create_dir_all(&folder).is_err() {
        return;
    }
    let worn = RefCell::new(dressed());
    // Kept for good: the host has nothing to stop watching for.
    std::mem::forget(surface::watch(&folder, move || {
        let now = dressed();
        if *worn.borrow() != now {
            worn.replace(now);
            dress();
        }
    }));
}

/// Gives the look to what is not a page: the compositor, for the corners,
/// the line and the shadow of every tile and whether what is behind a
/// see-through window is blurred, and other programs, for their accent. The desktop's own cards read it each time one shows.
pub fn dress() {
    let drawn = look::worn();
    // Other programs know a few colours by name. The nearest is theirs.
    let (schema, key) = ("org.gnome.desktop.interface", "accent-color");
    let known = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(schema, true))
        .is_some_and(|schema| schema.has_key(key));
    if known {
        let _ = gio::Settings::new(schema).set_string(key, look::named(drawn.accent));
    }
    let look::Colour(red, green, blue, _) = drawn.accent;
    let active = look::Colour(red, green, blue, 0.75).hex();
    let look::Colour(red, green, blue, _) = drawn.ink;
    let resting = look::Colour(red, green, blue, 0.1).hex();
    let code = format!(
        "hl.config({{ general = {{ col = {{ active_border = \"rgba({active})\", inactive_border = \"rgba({resting})\" }} }}, \
         decoration = {{ rounding = {}, blur = {{ enabled = {} }}, shadow = {{ enabled = {} }} }} }})",
        drawn.panel.round() as i64,
        drawn.glass,
        drawn.shade
    );
    // The compositor can take a moment, so it is asked away from the main loop.
    drop(gio::spawn_blocking(move || hyprland::eval(&code)));
}

/// The desktop's type, which the look asks for as `/geist.woff2` and
/// `/geist-mono.woff2`. It comes with the desktop, so nothing is installed.
pub(crate) const TYPE: &[u8] = include_bytes!("../assets/fonts/geist.woff2");
pub(crate) const FIGURES: &[u8] = include_bytes!("../assets/fonts/geist-mono.woff2");

/// Added to the look in a see-through window: the side of the frame lets
/// the desktop through, as far as the theme says. A theme with no glass makes it solid.
const SEE_THROUGH: &str = "@layer desktop { :root { --side: var(--glass-side); } }";

/// Added to the look in a see-through tile: the whole frame is glass, as a
/// popup's card is, with one thin line between the side and the rest. The page paints it from
/// the kit's variables, so a theme changes it with everything else.
const GLASS_TILE: &str = "@layer desktop { :root { --side: transparent; --content: transparent; }
    body { background: var(--glass); }
    body > nav { background: var(--side); }
    body > :is(header, main) { background: none; } }";

/// No inline code, and no source but the app's own files.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
    font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The policy for the desktop's own answers: nothing made out of one may do anything.
const SHUT: &str = "default-src 'none'";

/// The page's policy with the sites its manifest lists, so the engine
/// stops a request to anywhere else before it is made. `styles` lets the
/// page's own scripts write styles into it, which an editor component
/// does for its colours. No script comes of that: scripts are still the
/// app's own files and nothing else.
fn policy(sites: &[net::Site], styles: bool) -> String {
    let reach: String = sites
        .iter()
        .map(|site| format!(" https://{}", net::name(site)))
        .collect();
    let policy = POLICY.replace("connect-src 'self'", &format!("connect-src 'self'{reach}"));
    match styles {
        true => policy.replace("style-src 'self'", "style-src 'self' 'unsafe-inline'"),
        false => policy,
    }
}

/// The policy of an app's page, from its manifest. Only an app that came
/// with the desktop may ask for styles written by its scripts.
fn policy_of(desk: &Desk) -> String {
    let manifest = access::manifest(&desk.root);
    let styles = manifest.styles && desk.apps().ours(&desk.id);
    policy(&manifest.sites, styles)
}

/// For someone writing an app: with this set where the app is started,
/// what its page writes to its console goes to the service's log, and so
/// does an error nothing caught. A worker's console is not carried.
const CONSOLE: &str = "CLBR_CONSOLE";

/// Hands the page's console to the host, and leaves the console as it was.
const SAID: &str = "(() => {
    const words = part => {
        try {
            if (part instanceof Error) return `${part.name}: ${part.message}\n${part.stack ?? ''}`;
            return typeof part === 'string' ? part : JSON.stringify(part) ?? String(part);
        } catch { return String(part); }
    };
    const say = (level, parts) => {
        try { webkit.messageHandlers.said.postMessage(`${level}: ${parts.map(words).join(' ')}`); } catch {}
    };
    for (const level of ['debug', 'log', 'info', 'warn', 'error']) {
        const own = console[level];
        console[level] = (...parts) => { say(level, parts); own.apply(console, parts); };
    }
    addEventListener('error', event => say('error', [event.message, `at ${event.filename}:${event.lineno}`]));
    addEventListener('unhandledrejection', event => say('error', ['Nothing caught', event.reason]));
})();";

/// The most of one console line that is logged.
const SAID_MOST: usize = 4000;

/// Names the socket of the helper that connects to the internet for this app.
const HELPER: &str = "CLBR_NET";
/// What tells a program which desktop to open on.
const SCREEN: [&str; 2] = ["WAYLAND_DISPLAY", "DISPLAY"];

/// Where a card opens when nothing says which point of the bar it hangs
/// from: as far right as the screen goes, where the bar keeps its settings.
const EDGE: u32 = 20_000;

/// A script world of the desktop's own, which the page's scripts cannot reach.
const WORLD: &str = "desktop";

/// Tells the host what the page's policy stopped, so the person hears of it.
const REPORT: &str = "addEventListener('securitypolicyviolation', event => {
    if (event.isTrusted && /^(https?|wss?):/.test(event.blockedURI))
        webkit.messageHandlers.blocked.postMessage(event.blockedURI);
}, true);";

/// Tells the host how tall the page's content is, for a window that is
/// only as tall as what it holds.
const MEASURE: &str = "addEventListener('DOMContentLoaded', () => {
    let last = -1;
    const tell = () => {
        const height = Math.ceil(document.documentElement.getBoundingClientRect().height);
        if (height !== last) webkit.messageHandlers.height.postMessage(last = height);
    };
    new ResizeObserver(tell).observe(document.documentElement);
    tell();
});";

/// Added to the look in a corner: the page is as tall as what it holds, and
/// paints nothing of its own behind that.
const HELD: &str =
    "@layer desktop { html, body { height: auto; background: none; } body { display: block; } }";

/// Tells the host where a popup's page drew its card, as shares of the
/// window: from the left, from the top, across and down. The card is the
/// body, measured as it is laid out, not as it moves while it arrives.
const TRACE: &str = "addEventListener('DOMContentLoaded', () => {
    let last = '';
    const tell = () => {
        const page = document.documentElement, card = document.body;
        const from = page.getBoundingClientRect(), room = getComputedStyle(page);
        const shares = [(from.left + parseFloat(room.paddingLeft)) / innerWidth,
            (from.top + parseFloat(room.paddingTop)) / innerHeight,
            card.offsetWidth / innerWidth, card.offsetHeight / innerHeight];
        const now = shares.map(share => share.toFixed(4)).join(' ');
        if (now !== last) webkit.messageHandlers.card.postMessage(last = now);
    };
    const sizes = new ResizeObserver(tell);
    sizes.observe(document.body);
    sizes.observe(document.documentElement);
    addEventListener('resize', tell);
    tell();
});";

/// Added to the look in a popup. Its window is as large as its card may
/// ever be, and the page draws the card: the body, as wide and as tall as
/// what it holds and no larger than the window has room for, under the
/// item in the bar, which the host gives as --under. What does not fit
/// scrolls inside `main`. The window has no frame from the compositor, so
/// the card is glass with its own edge and shadow, and the desktop shows
/// around it.
fn hung() -> String {
    let (top, side, bottom) = surface::SHADE;
    format!(
        "@layer desktop {{
    html {{
        width: max-content; max-width: 100vw; height: auto; overflow: hidden;
        padding: {top}px {side}px {bottom}px;
        /* A root with no picture behind it takes the body's, over the whole window. */
        background: linear-gradient(transparent, transparent);
        transform: translateX(clamp(0px, calc(var(--under, 50vw) - 50%), calc(100vw - 100%)));
        /* The card grows out of its item in the bar and settles with a small spring. */
        transform-origin: var(--under, 50vw) {top}px;
        animation: arrive var(--panel-enter) var(--panel-spring) both;
    }}
    /* Closed, a popup stays drawn, out of sight. The host marks it away: the card goes back
       toward its item, and arrives again each time it is opened. */
    html[data-away] {{ opacity: 0; animation: leave var(--panel-exit) var(--ease-exit) both; }}
    html[data-away] body > * {{ animation: none; }}
    body {{
        display: flex; flex-direction: column; height: auto; max-height: calc(100vh - {room}px);
        background: var(--panel-fill);
        border: 1px solid var(--glass-edge); border-radius: var(--round-panel);
        box-shadow: var(--glass-shade);
    }}
    /* What the card holds comes a moment after the card. */
    body > * {{ animation: inside var(--panel-enter) var(--ease-enter) both; }}
    body > :is(nav, header, main) {{ min-height: 0; max-width: 100%; background: none; box-shadow: none; }}
    body > main {{ padding: var(--panel-inset); }}
    @keyframes arrive {{ from {{ opacity: 0; scale: var(--panel-scale); }} 30% {{ opacity: 1; }} }}
    @keyframes leave {{ from {{ opacity: 1; scale: 1; }} to {{ opacity: 0; scale: .96 .91; }} }}
    @keyframes inside {{ from {{ opacity: 0; translate: 0 -.65rem; }} }}
    @media (prefers-reduced-motion: reduce) {{ html, html[data-away], body > * {{ animation: none; }} }}
}}",
        room = top + bottom
    )
}

/// Reads the head of a proxy request or reply, up to its blank line.
async fn head(stream: &gio::InputStream) -> Option<Vec<u8>> {
    let mut head = Vec::new();
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let chunk = stream.read_future(vec![0; 2048], glib::Priority::DEFAULT);
        let (chunk, read) = chunk.await.ok().filter(|(_, read)| *read > 0)?;
        head.extend_from_slice(&chunk[..read]);
        if head.len() > 8192 {
            return None;
        }
    }
    Some(head)
}

/// App names are plain, so they are safe in an address and in a file name.
pub fn valid(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// An app is named by its directory. The name becomes part of its address.
pub fn id(root: &Path) -> Option<String> {
    let name = root.file_name()?.to_str()?;
    valid(name).then(|| name.to_owned())
}

/// Maps a request path to a file inside `root`, which must be canonical.
/// Links and `..` that lead outside the app find nothing.
pub fn resolve(root: &Path, path: &str) -> Option<PathBuf> {
    let relative = path.trim_start_matches('/');
    let relative = if relative.is_empty() {
        "index.html"
    } else {
        relative
    };
    let file = root.join(relative).canonicalize().ok()?;
    (file.starts_with(root) && file.is_file()).then_some(file)
}

pub fn content_type(file: &Path) -> &'static str {
    match file.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "jxl" => "image/jxl",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

pub fn address(id: &str) -> String {
    format!("{SCHEME}://{id}/")
}

/// The policy an answer carries, for a page or worker made out of it.
fn held(response: &URISchemeResponse, policy: &str) {
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    headers.append("Content-Security-Policy", policy);
    response.set_http_headers(headers);
}

/// Answers with something of the desktop's own, which is never a page.
pub(crate) fn send(request: &URISchemeRequest, status: u32, kind: &str, body: Vec<u8>) {
    let length = body.len() as i64;
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(body));
    let response = URISchemeResponse::new(&stream, length);
    response.set_status(status, None);
    response.set_content_type(kind);
    held(&response, SHUT);
    request.finish_with_response(&response);
}

pub(crate) fn answer(request: &URISchemeRequest, output: Value) {
    send(request, 200, "application/json", output.to_string().into());
}

/// `error` becomes the name of the exception the app's JavaScript catches.
pub(crate) fn refuse(request: &URISchemeRequest, status: u32, error: &str, message: &str) {
    let output = json!({ "error": error, "message": message });
    send(
        request,
        status,
        "application/json",
        output.to_string().into(),
    );
}

/// One thing an app can reach on the desktop.
struct Part {
    name: &'static str,
    /// A value can be read once or watched. Anything else is a call.
    value: bool,
    /// The access it needs. `None` is open to every app.
    access: Option<&'static str>,
    about: &'static str,
}

/// Everything an app can reach, in one table. The host checks calls against
/// it, and developers and agents read it through `desktop.describe`.
const PARTS: [Part; 89] = [
    Part {
        name: "drawer.unread",
        value: true,
        access: None,
        about: "Bundled bar and drawer only. How many notices are unread, without their content.",
    },
    Part {
        name: "storage.get",
        value: false,
        access: Some(access::STORAGE),
        about: "Read this app's JSON value by key, or null if absent.",
    },
    Part {
        name: "storage.set",
        value: false,
        access: Some(access::STORAGE),
        about: "Replace this app's JSON value by key. Up to 60 KiB each, 256 keys.",
    },
    Part {
        name: "storage.remove",
        value: false,
        access: Some(access::STORAGE),
        about: "Remove this app's value by key.",
    },
    Part {
        name: "events.emit",
        value: false,
        access: Some(access::BACKEND),
        about: "Send a live JSON message to this app's listening contexts.",
    },
    Part {
        name: "events",
        value: true,
        access: Some(access::BACKEND),
        about: "Live messages from this app's own views and backend.",
    },
    Part {
        name: "system.stats",
        value: true,
        access: Some("system.stats"),
        about: "How busy this computer is: { cpu: { threads, load }, memory: { total, available } }. \
            Load runs from 0 to 1 and memory is in bytes. Watching gives a reading every second.",
    },
    Part {
        name: "apps.list",
        value: false,
        access: Some("apps.list"),
        about: "Every installed app: [{ app, name, surface, opens, about, words, kind, glyph, \
            icon }]. The surface is \"tile\", \"panel\", \"bar\", \"drawer\", \"sign\" or \"corner\". `glyph` names \
            one of the desktop's icons, at /icons/<glyph>.svg. After the desktop's own apps \
            come the programs installed on this computer, each a tile with { program: true, \
            about, icon } and a name ending in .desktop. With `icon`, an app's or a program's \
            own picture is at /desktop/apps/icon/<app>.",
    },
    Part {
        name: "workspaces",
        value: true,
        access: Some("workspaces"),
        about: "The workspaces that hold windows or are showing: [{ id, windows, showing }].",
    },
    Part {
        name: "workspaces.show",
        value: false,
        access: Some("workspaces"),
        about: "Takes { id } from 1 to 10 and brings that workspace to the screen.",
    },
    Part {
        name: "notifications.send",
        value: false,
        access: Some("notifications.send"),
        about: "Takes { title, body } and shows the person a notification from this app. \
            Gives { id }. The title is cut at 80 characters and the body at 400. The desktop \
            keeps the newest 5 from one app.",
    },
    Part {
        name: "notifications",
        value: true,
        access: Some("notifications"),
        about: "Active banners, newest first: \
            [{ id, app, name, title, body, time }]. An app from outside the desktop has no app. \
            Time is in milliseconds since 1970. One the desktop keeps up until something is \
            over also has stays: true.",
    },
    Part {
        name: "notifications.expire",
        value: false,
        access: Some("notifications"),
        about: "Takes { id } and retires an unpinned banner without marking it read.",
    },
    Part {
        name: "notifications.history",
        value: true,
        access: Some("notifications.history"),
        about: "Up to 50 notices from this session, newest first, including expired banners. \
            Each has id, app, name, title, body, time, read and optionally stays.",
    },
    Part {
        name: "notifications.update",
        value: false,
        access: Some("notifications.history"),
        about: "Takes { ids, action } for up to 50 notification ids. The action is read, unread or clear.",
    },
    Part {
        name: "notifications.dismiss",
        value: false,
        access: Some("notifications"),
        about: "Takes { id } and takes that notification away for good.",
    },
    Part {
        name: "background.list",
        value: false,
        access: Some(access::BACKGROUND),
        about: "The pictures that can go behind everything: [{ id, name, own, chosen, picture }]. \
            They are the ones that came with the desktop and the person's own, from \
            Pictures/backgrounds in their home. own is true for one of theirs, chosen for the one \
            that shows now, and picture is where a small copy is read: /desktop/background/<id>.",
    },
    Part {
        name: "background.set",
        value: false,
        access: Some("background.change"),
        about: "Takes { id }, as background.list gave it, and puts that picture behind \
            everything, now and at every start. The new picture fades in over the old one.",
    },
    Part {
        name: "background.colours",
        value: false,
        access: Some(access::BACKGROUND),
        about: "Takes { id }, as background.list gave it, and gives up to five colours that \
            stand out in that picture, the one with the most room in it first: [\"#rrggbb\"]. \
            Any of them can be the desktop's accent, with look.set.",
    },
    Part {
        name: "look.list",
        value: false,
        access: Some(access::LOOK),
        about: "The desktop's look: { theme, accent, themes }. `theme` is the id of the theme \
            the person chose and `accent` a colour picked over the theme's own, as \"#rrggbb\", \
            or null. `themes` is every theme there is: [{ id, name, about, own, chosen, values \
            }]. own is true for one of the person's, from colibrium/themes in their settings. \
            `values` is every value of the look as that theme has it, by name, such as \
            \"--accent\": set them on an element to draw anything inside it in that theme.",
    },
    Part {
        name: "look.set",
        value: false,
        access: Some("look.change"),
        about: "Takes { theme }, an id look.list gave, or { accent }, a colour as \"#rrggbb\" \
            or null for the theme's own, or both. Every app, every tile's frame and the \
            desktop's own cards change at once, and other programs are given the nearest \
            accent they know.",
    },
    Part {
        name: "sound",
        value: true,
        access: Some("sound"),
        about: "The sound of this computer: { volume, muted, output }. The volume runs from 0 \
            to 1 and the output is the name of what it plays through. It is null when there is \
            nothing to play through. Watching gives it again each time it changes, whatever \
            changed it.",
    },
    Part {
        name: "sound.set",
        value: false,
        access: Some("sound.change"),
        about: "Takes { volume, muted }, either or both: a volume from 0 to 1, and true or \
            false. Changes the output in use.",
    },
    Part {
        name: "displays",
        value: true,
        access: Some("displays"),
        about: "The monitors and how they are set: { monitors, text, keep }. Each monitor is \
            { name, title, width, height, rate, scale, x, y, ppi, rates, scales, brightness, \
            main }. `rates` and `scales` are what it can be set to. `brightness` runs from 0 to \
            1, is null until the monitor has been asked and false if it does not take its \
            brightness from the computer. `text` is the size of text, 1 being usual. `keep` is \
            the seconds left to keep a scale or rate that was just set, and null otherwise.",
    },
    Part {
        name: "displays.set",
        value: false,
        access: Some("displays.change"),
        about: "Takes { name } with any of scale, rate, x and y, and brightness, or takes \
            { text }. A scale or rate must be one the monitor offers. It is tried for 15 \
            seconds and goes back unless displays.keep is called, so a setting the monitor \
            cannot show never leaves the person without a picture.",
    },
    Part {
        name: "displays.keep",
        value: false,
        access: Some("displays.change"),
        about: "Takes { keep }. True keeps the scale or rate being tried, for this session and \
            the next. False puts back what was there before.",
    },
    Part {
        name: "bluetooth",
        value: true,
        access: Some("bluetooth"),
        about: "Bluetooth on this computer: { on, blocked, searching, name, devices, pairing }. \
            Each device is { id, name, kind, paired, connected, battery, strength }: the \
            connected ones first, then the paired ones, then those a search heard. `id` is \
            the desktop's own name for the device, to hand back to the calls below; it \
            means nothing elsewhere and no address is ever given. `kind` is audio, keyboard, \
            mouse, gamepad, phone, computer, screen, printer or other. `battery` and \
            `strength` run from 0 to 1, or are null when not known. `pairing` is null, or \
            { id, name, code, how } while a device is paired and there is a code for the \
            person: with `how` confirm they say whether the device shows the same code, \
            with type they type it on the device. `name` at the top is what other devices \
            see this computer called. It is null when the computer has no Bluetooth. \
            Watching gives it again each time it changes.",
    },
    Part {
        name: "bluetooth.search",
        value: false,
        access: Some("bluetooth"),
        about: "Searches for devices for half a minute. The devices watched change as they \
            are heard.",
    },
    Part {
        name: "bluetooth.set",
        value: false,
        access: Some("bluetooth.change"),
        about: "Takes { on } and turns Bluetooth on or off.",
    },
    Part {
        name: "bluetooth.connect",
        value: false,
        access: Some("bluetooth.change"),
        about: "Takes { id } and connects that device, pairing with it first if it never \
            was, answering once it is connected. While it pairs, watch `pairing`. It \
            refuses with a NotFoundError when the device does not answer, an AbortError \
            when the pairing was stopped or the device said no, a SecurityError when the \
            two did not agree, and a NotSupportedError when it offers nothing this \
            computer can use.",
    },
    Part {
        name: "bluetooth.answer",
        value: false,
        access: Some("bluetooth.change"),
        about: "Takes { yes }: the person's answer to the code of the pairing under way. \
            No also stops a pairing whose code is typed on the device.",
    },
    Part {
        name: "bluetooth.disconnect",
        value: false,
        access: Some("bluetooth.change"),
        about: "Takes { id } and lets that device go. It stays paired.",
    },
    Part {
        name: "bluetooth.forget",
        value: false,
        access: Some("bluetooth.change"),
        about: "Takes { id } and forgets that device and its keys.",
    },
    Part {
        name: "keys",
        value: true,
        access: Some("keys"),
        about: "Every keyboard shortcut: [{ keys, does, yours, app }]. `keys` is as a \
            person reads them, \"Super + Shift + E\", and `does` says what they do. The \
            person's own come first, with `yours` true and the `app` they open; the \
            desktop's follow. Watching gives the list again when the person's change.",
    },
    Part {
        name: "keys.name",
        value: false,
        access: Some("keys"),
        about: "Takes { super, ctrl, alt, shift, code }: what was held, and the key by its \
            place as a keydown event names it, \"KeyE\". Answers { keys, taken }: how a \
            person reads them, and what already uses them, or null. It refuses keys that \
            cannot be a shortcut, and says why.",
    },
    Part {
        name: "keys.add",
        value: false,
        access: Some("keys.change"),
        about: "Takes { super, ctrl, alt, shift, code, app } and makes those keys open that \
            app or program, now and after every start. A shortcut is pressed with Super, \
            or with Ctrl and Alt together. Keys that already do something are refused. A \
            shortcut opens something installed and can run nothing else.",
    },
    Part {
        name: "keys.remove",
        value: false,
        access: Some("keys.change"),
        about: "Takes { keys } as the list gives them and removes that shortcut of the \
            person's. The desktop's own cannot be removed.",
    },
    Part {
        name: "keys.listen",
        value: false,
        access: Some("keys.change"),
        about: "Takes { on }. While on, the desktop's shortcuts do not run and their keys \
            reach the app's window, so it can read the keys of a new shortcut and say what \
            already uses them. It works only while that window has the keyboard, and ends \
            at Escape, when another window takes the keyboard, and after ten seconds.",
    },
    Part {
        name: "keys.set",
        value: false,
        access: Some("keys.change"),
        about: "Takes { keys, super, ctrl, alt, shift, code }: the keys a shortcut has now, as \
            the list gives them, and the keys to give it. It works for the person's shortcuts \
            and for the desktop's own. Keys that already do something are refused.",
    },
    Part {
        name: "keys.reset",
        value: false,
        access: Some("keys.change"),
        about: "Takes { keys } as the list gives them and gives that shortcut of the desktop's \
            the keys it came with again.",
    },
    Part {
        name: "wifi",
        value: true,
        access: Some("wifi"),
        about: "Wi-Fi on this computer: { on, blocked, state, name, networks, known }. `state` \
            is off, idle, joining or joined, and `name` the network in use or being joined. \
            Each network in range is { name, strength, security, known, joined, joining }, \
            the one in use first: `strength` runs from 0 to 1, `security` is open, password, \
            enterprise or wep, and `known` says it was joined before and needs no password. \
            `known` at the top names every saved network, in range or not. `blocked` is true \
            when Wi-Fi is switched off on the computer itself. It is null when the computer \
            has no Wi-Fi. Watching gives it again each time it changes. No saved password is \
            ever given.",
    },
    Part {
        name: "wifi.scan",
        value: false,
        access: Some("wifi"),
        about: "Listens for networks again. The networks watched change as they are heard.",
    },
    Part {
        name: "wifi.set",
        value: false,
        access: Some("wifi.change"),
        about: "Takes { on } and turns Wi-Fi on or off.",
    },
    Part {
        name: "wifi.join",
        value: false,
        access: Some("wifi.change"),
        about: "Takes { name, password } and joins that network in range, answering once it \
            has let this computer in. A known network needs no password. It refuses with a \
            PasswordError when the page should ask the person for the password, or ask \
            again: the message says which. A network that was not joined is not saved.",
    },
    Part {
        name: "wifi.leave",
        value: false,
        access: Some("wifi.change"),
        about: "Leaves the network in use. Nothing is joined again until the person joins \
            one or turns Wi-Fi off and on.",
    },
    Part {
        name: "wifi.forget",
        value: false,
        access: Some("wifi.change"),
        about: "Takes { name } and forgets that saved network and its password.",
    },
    Part {
        name: "bar.set",
        value: false,
        access: Some(access::ITEM),
        about: "Takes { text }, up to 16 characters, and shows it on this app's item in the bar. \
            Describe the item under \"bar\" in app.json: { section, icon, text, opens, menu, \
            size, refresh: { page, every } }. The bar draws the item. No code of the app runs \
            there. `opens` is a page shown in a card under the item at a click, and `menu` one \
            shown at a press of the other button. The card is as large as what the page's body \
            holds, so give `main` a width in CSS. `size` is the widest and the tallest the \
            card may grow, and what does not fit scrolls inside `main`.",
    },
    Part {
        name: "bar.pressed",
        value: true,
        access: Some(access::ITEM),
        about: "For a page that is an item's menu: which of this app's items the person asked \
            the menu of. { start } for an item that stands for a program, as programs.running \
            names it, and {} for an app's one item.",
    },
    Part {
        name: "bar.items",
        value: true,
        access: Some("bar.items"),
        about: "For the app that is the bar. The items the person allowed: \
            [{ app, key, name, section, icon, text, opens, menu }]. The icon is an address. A named icon at /icons/<name>.svg takes the bar colour. \
            `opens` says whether a click does anything, and `menu` whether the item has a \
            menu. An app may ask for one item for each program running in the background, \
            with \"each\": \"program\": those share the app, differ in key, and carry the \
            program's name and picture, with the app's own picture as `spare`.",
    },
    Part {
        name: "bar.open",
        value: false,
        access: Some("bar.items"),
        about: "For the app that is the bar. Takes { key, at } for a click on an item. It \
            opens the page the item leads to, under the point `at` pixels from the left of \
            the screen, and opening one that is open closes it. The drawer toggles its reserved \
            strip instead. For an item that stands for a \
            program it opens that program, which the desktop does itself: no page of the \
            item's app runs.",
    },
    Part {
        name: "bar.menu",
        value: false,
        access: Some("bar.items"),
        about: "For the app that is the bar. Takes { key, at } and shows the item's menu, a \
            page of the item's app, in a card under that point. The page is told which item \
            through bar.pressed.",
    },
    Part {
        name: "apps.open",
        value: false,
        access: Some("apps.open"),
        about: "Takes { app } and opens that app. Opening a panel that is showing hides it. A \
            program installed on this computer starts as the person, outside the limits the \
            desktop puts on its own apps, with nothing given to it to open.",
    },
    Part {
        name: "programs.running",
        value: true,
        access: Some(access::RUNNING),
        about: "Every program the desktop started that still runs, oldest first: \
            [{ start, program, name, background, memory }]. `background` is true once it has \
            shown no window for a few seconds. `program` is the name apps.open takes, or null \
            if it was removed since. Memory is in bytes. With this, a program's picture is at \
            /desktop/apps/icon/<program>.",
    },
    Part {
        name: "programs.quit",
        value: false,
        access: Some("programs.quit"),
        about: "Takes { start } from programs.running and asks every process of that start to \
            close. It answers once it has asked. The list then shows whether the program went.",
    },
    Part {
        name: "power.do",
        value: false,
        access: Some(access::POWER),
        about: "Takes { what }: \"lock\" locks the screen, \"sleep\" locks it and puts the \
            computer to sleep, \"leave\" ends the session and everything open in it, \
            \"restart\" restarts the computer and \"off\" switches it off. Nothing is asked \
            first: the page asks the person. It answers once the system took it, or says \
            why the system would not.",
    },
    Part {
        name: "awake",
        value: true,
        access: Some(access::AWAKE),
        about: "What the computer does by itself after a time with no keys and no pointer: \
            { on, lock, screen, sleep }. The three times are in seconds, and 0 is never: when \
            the screen locks, when it goes dark and when the computer sleeps. `on` is true \
            while the person keeps the computer awake, and then none of the three happens. \
            Watching gives it again whenever it changes.",
    },
    Part {
        name: "awake.set",
        value: false,
        access: Some(access::AWAKE),
        about: "Takes { on, lock, screen, sleep }, any of them: `on` as true or false, and a \
            time as whole minutes in seconds, from 60 to 86400, or 0 for never. Keeping the \
            computer awake lasts until it is turned off again or the person logs out.",
    },
    Part {
        name: "clips",
        value: true,
        access: Some(access::CLIPBOARD),
        about: "What the person copied lately, newest first, fifty at most, until they log \
            out: [{ id, kind, time, size }]. kind is \"text\", with `text`, its start on one \
            line, or \"picture\", with width, height and `picture`, where a small copy is \
            read: /desktop/clip/<id>. Time is in milliseconds since 1970. What a password \
            manager marked as a secret is never among them. Watching gives the list again \
            whenever it changes.",
    },
    Part {
        name: "clips.paste",
        value: false,
        access: Some(access::CLIPBOARD),
        about: "Takes { id }, as clips gave it. Puts that one back on the clipboard, closes \
            this app's window, and pastes into the window the person was in.",
    },
    Part {
        name: "clips.forget",
        value: false,
        access: Some(access::CLIPBOARD),
        about: "Takes { id } and takes that one away for good.",
    },
    Part {
        name: "launcher.show",
        value: false,
        access: Some(access::LAUNCHER),
        about: "Shows the launcher, as its key does. If it is showing, hides it. The bar's \
            mark does this. It opens no app: the person picks one in the launcher.",
    },
    Part {
        name: "packages.search",
        value: false,
        access: Some(access::SOFTWARE),
        about: "Takes { query } and gives the packages that match every word, best first: up to \
            40 apps and up to 40 other packages. [{ package, name, about, maker, version, repo, installed, \
            newer, app, icon }]. `newer` says an installed package has an update. With `icon`, \
            its picture is at /desktop/icon/<package>, and one sized for a row in a list at \
            /desktop/icon/small/<package>.",
    },
    Part {
        name: "packages.lookup",
        value: false,
        access: Some(access::SOFTWARE),
        about: "Takes { names }, up to 40 package names. Gives search rows in order, skipping missing packages.",
    },
    Part {
        name: "packages.installed",
        value: false,
        access: Some(access::SOFTWARE),
        about: "The software on this computer that the person would know, in the same shape: \
            apps first, then packages they asked for by name.",
    },
    Part {
        name: "packages.info",
        value: false,
        access: Some(access::SOFTWARE),
        about: "Takes { package } and gives it in full: the same fields with { text, site, \
            license, download, size, packager, built, needs, have, signed }. `have` is the \
            version installed and `needs` counts the packages it depends on.",
    },
    Part {
        name: "packages.community",
        value: false,
        access: Some(access::COMMUNITY),
        about: "Takes { query } and searches the community's packages, the AUR, which Arch Linux \
            does not check. The words leave the computer for aur.archlinux.org. Gives up to 30, \
            likeliest first: [{ package, name, about, version, community: true, maintainer, votes, \
            added, changed, flagged, site, page }]. The three times are seconds since 1970. \
            `maintainer` is null when nobody looks after it and `flagged` is set when someone \
            marked it out of date. NetworkError carries why a search could not be made.",
    },
    Part {
        name: "packages.install",
        value: false,
        access: Some(access::CHANGE),
        about: "Takes { package } and installs it with what it needs, from Arch Linux's own \
            packages. The desktop says what will change and asks the person for their password, \
            every time. It answers when the work is done. NotAllowedError means the person did \
            not allow it, InvalidStateError that another change is running, and OperationError \
            carries why pacman could not.",
    },
    Part {
        name: "packages.build",
        value: false,
        access: Some(access::CHANGE),
        about: "Takes { package }, the name of a community build from packages.community, and \
            makes it on this computer from its recipe, away from the person's files, then \
            installs it. It needs packages.community allowed too. The desktop says who keeps \
            the recipe, where it downloads from and what else is installed for it, and asks \
            for the password once, before the build. This can take minutes, and \
            packages.progress says where it is. The same errors as \
            packages.install.",
    },
    Part {
        name: "packages.progress",
        value: true,
        access: Some(access::CHANGE),
        about: "The change to the software that is running now, whichever app asked for it, or \
            null: { package, work, step, share, since }. `work` is install, remove or build. `step` is \
            one of preparing, asking, needs, downloading, unpacking, building, packing, \
            installing and removing: `asking` means the password card is up and the work waits \
            for the person, and `needs` that what a build needs is being installed. `share` \
            runs from 0 to 1 where the step can tell how far it is, and is null where it cannot. \
            `since` is when the step began, in milliseconds since 1970: a build can stay at \
            one step for a long time.",
    },
    Part {
        name: "packages.remove",
        value: false,
        access: Some(access::CHANGE),
        about: "Takes { package } and removes it, with what came with it that nothing else \
            needs. The same password and the same errors as packages.install.",
    },
    Part {
        name: "window.close",
        value: false,
        access: None,
        about: "Closes this app's window. A panel or bar is hidden and stays ready.",
    },
    Part {
        name: "window.unsaved",
        value: false,
        access: None,
        about: "Takes { unsaved }. While it is true, closing the app's tile first fires the \
            window event `leave`, for the page to ask about the work that is not saved. The \
            page then calls window.close, or this again to stay open. A second close with \
            no word from the page closes the tile.",
    },
    Part {
        name: "access.state",
        value: false,
        access: None,
        about: "Takes { kind } and gives { state }: \"allowed\", \"denied\" or \"ask\" for something \
            this app's app.json lists. It never asks the person.",
    },
    Part {
        name: "access.list",
        value: true,
        access: Some(access::MANAGE),
        about: "Every app with what it asks for and the person's answers.",
    },
    Part {
        name: "access.set",
        value: false,
        access: Some(access::MANAGE),
        about: "Takes { app, kind, state }. Turns an app's access off with \"denied\" or has the \
            desktop ask again with \"ask\". It cannot allow anything.",
    },
    Part {
        name: "sites.list",
        value: false,
        access: Some(access::SITES),
        about: "The websites the person made apps of: [{ app, name, address, host, also, \
            glyph, icon }]. Hand one to <clbr-mark> for its picture. Only the desktop's own \
            Websites app may ask, as for the four calls after this one.",
    },
    Part {
        name: "sites.look",
        value: false,
        access: Some(access::SITES),
        about: "Takes { address }, as a person types one: \"gmail.com\". The desktop loads \
            the site where no window shows and nothing is kept, and answers { address, host, \
            name, picture, also }: the address made whole, what the site is called, its \
            picture as an address a page can show or null, and the other hosts the address \
            led through. It refuses, and says why, when the site cannot be reached.",
    },
    Part {
        name: "sites.add",
        value: false,
        access: Some(access::SITES),
        about: "Takes { address, name } and makes an app of that website, with the picture \
            and the other hosts the last look at that address found. Answers { app }. The \
            app shows the site in a window of its own with a sign-in of its own, and its \
            pages get nothing of the desktop.",
    },
    Part {
        name: "sites.remove",
        value: false,
        access: Some(access::SITES),
        about: "Takes { app } as the list names it. Closes that website's app, and removes \
            it and the sign-in the site kept on this computer. Answers { name }.",
    },
    Part {
        name: "sites.open",
        value: false,
        access: Some(access::SITES),
        about: "Takes { app } as the list names it and opens that website's app.",
    },
    Part {
        name: "commands.list",
        value: false,
        access: Some(access::COMMANDS),
        about: "The terminal commands the person made apps of: [{ app, name, command, glyph, \
            icon }]. Hand one to <clbr-mark> for its picture. Only the desktop's own Commands \
            app may ask, as for the four calls after this one.",
    },
    Part {
        name: "commands.look",
        value: false,
        access: Some(access::COMMANDS),
        about: "Takes { command }, as a person types one: \"btop\". Answers { command, name, \
            program, picture, glyph }: the command as it will be run, what to call the app, \
            the program it starts or null, and that program's picture as an address a page \
            can show or null. It runs nothing but the person's shell, asked whether it finds \
            the program, and refuses, saying so, when it does not.",
    },
    Part {
        name: "commands.add",
        value: false,
        access: Some(access::COMMANDS),
        about: "Takes { command, name } and makes an app of that command, with the picture \
            the desktop finds for it. Answers { app }. The app is a window with a terminal \
            that runs the command as the person's shell does, with nothing held back, so \
            show the command in full before asking for this.",
    },
    Part {
        name: "commands.remove",
        value: false,
        access: Some(access::COMMANDS),
        about: "Takes { app } as the list names it. Closes that command's app, which ends \
            what it runs, and removes it. Answers { name }.",
    },
    Part {
        name: "commands.open",
        value: false,
        access: Some(access::COMMANDS),
        about: "Takes { app } as the list names it and opens that command's app.",
    },
    Part {
        name: "files.opened",
        value: false,
        access: None,
        about: "The file the person opened this app with: { name, type, size, address }, or \
            null when it was opened by itself. Read the bytes at `address`, as the source of \
            an image or with fetch: no other file can be read. Only an app that came with the \
            desktop is ever opened with a file, of a kind its app.json lists under \"opens\". \
            It refuses, and says why, when the file it was given cannot be shown.",
    },
    Part {
        name: "files.pick",
        value: false,
        access: None,
        about: "Shows the person the window to pick a file in, with the kinds this app's \
            app.json lists under \"opens\". The file they pick takes the place of the one \
            the app held: it answers as files.opened does, or null when they picked none. \
            The page names no file and no folder. Only for an app that came with the desktop.",
    },
    Part {
        name: "files.place",
        value: false,
        access: None,
        about: "Takes { name }, a name to offer and no folder. Shows the person the window \
            to save in, and answers { name } with the name they gave, or null. The text \
            then written with PUT to /desktop/opened/new becomes that file, which the app \
            holds from then on. Only for an app that came with the desktop that edits text.",
    },
    Part {
        name: "desktop.describe",
        value: false,
        access: None,
        about: "This list: every value and call with the access it needs, and whether a \
            background script may use it.",
    },
];

fn part(name: &str) -> Option<&'static Part> {
    PARTS.iter().find(|part| part.name == name)
}

/// The access each desktop call needs. `Some(None)` is open to every app.
fn needs(call: &str) -> Option<Option<&'static str>> {
    part(call).map(|part| part.access)
}

/// The kind of access a request would use, when a script with no window
/// may not have it. A picture the desktop serves counts as the kind that
/// lets a page see it.
fn kept_from_unseen(name: &str) -> Option<&'static str> {
    let pictures = [
        (PICTURE, access::RUNNING),
        (ICON, access::SOFTWARE),
        (BEHIND, access::BACKGROUND),
        (COPIED, access::CLIPBOARD),
    ];
    let picture = pictures.iter().find(|(start, _)| name.starts_with(start));
    let kind = match picture {
        Some((_, kind)) => *kind,
        None => part(name.strip_prefix(WATCH).unwrap_or(name))?.access?,
    };
    (!access::unseen(kind)).then_some(kind)
}

/// A held request to watch a value is named with this before the value.
const WATCH: &str = "watch/";

/// A page watching a value. The host writes one line to `out` each time the
/// value changes, and the page's request reads the other end through `link`.
struct Watch {
    part: &'static Part,
    out: UnixStream,
    _link: gio::SocketConnection,
    /// The engine keeps the request only while the page is still reading.
    page: glib::WeakRef<URISchemeRequest>,
    last: String,
    /// The person must be asked again before more is sent.
    paused: bool,
}

impl Watch {
    /// Whether the page has stopped watching: it was hidden, reloaded or closed.
    fn gone(&self) -> bool {
        self.page.upgrade().is_none()
    }

    /// Sends a line unless the page already has it. False when the line can
    /// no longer be used.
    fn send(&mut self, line: &str) -> bool {
        if self.last == line {
            return true;
        }
        match self.out.write(line.as_bytes()) {
            Ok(sent) if sent == line.len() => self.last = line.to_owned(),
            // The page is busy. It gets the next value instead of this one.
            Err(err) if err.kind() == ErrorKind::WouldBlock => {}
            // The page has gone, or the line is no longer whole.
            _ => return false,
        }
        true
    }
}

fn read(path: &str) -> Option<String> {
    fs::read_to_string(path).ok()
}

/// A call held until the person answers: the access it needs, its name,
/// its input and where to send the result.
type Waiting = (&'static str, String, Value, URISchemeRequest);

/// How many calls may wait for one answer. An app that keeps calling while
/// the person decides is told to stop.
const PATIENCE: usize = 16;

/// One thing on the desktop's card, in its words, and whether it starts switched on.
pub struct Line {
    pub kind: &'static str,
    pub words: String,
    pub on: bool,
}

/// What the desktop puts to the person at once: everything an app asks for.
/// A review shows what is already answered, so the person can change it.
pub struct Card {
    pub app: String,
    pub lines: Vec<Line>,
    pub review: bool,
}

/// Puts a card to the person, or takes it away with `None`.
type Question = Box<dyn Fn(Option<&Card>)>;

/// What the person can do about something the desktop stopped.
#[derive(Clone, Copy, PartialEq)]
pub enum Remedy {
    /// Open the card again to change an answer.
    Review,
    /// Load the app's page again.
    Reload,
}

/// Tells the person what the desktop stopped and why, so an app never
/// fails without a word.
type Warning = Box<dyn Fn(&str, Option<Remedy>)>;

/// Hears how tall a page's content is, in pixels.
type Fit = Box<dyn Fn(i32)>;
type Shape = Box<dyn Fn([f64; 4])>;

/// Starts an app from the desktop's folder, in a service of its own.
const START: &str = "start-app";

/// The app that is the launcher, by its folder. The key for it opens the same one.
const LAUNCHER: &str = "launcher";

/// Where the desktop's host answers on the session bus. It shows the
/// popups of every app, each page in a process of its own.
pub const HOST: &str = "dev.colibrium.host";
pub const HOST_PATH: &str = "/dev/colibrium/host";
pub const HOST_CALLS: &str = "dev.colibrium.Host";

/// One running app's line to the desktop. Every call is checked against the
/// app's manifest and the person's answers here, outside the app.
pub struct Desk {
    id: String,
    root: PathBuf,
    apps: Apps,
    store: Store,
    waiting: RefCell<Vec<Waiting>>,
    /// What the card on screen asks about. Empty when there is no card.
    asking: RefCell<Vec<&'static str>>,
    /// Whether the card should be up while anything is unanswered.
    wanted: Cell<bool>,
    /// Whether the person asked to see every answer again.
    reviewing: Cell<bool>,
    question: RefCell<Option<Question>>,
    warning: RefCell<Option<Warning>>,
    /// Closes the app's window when the page asks.
    closing: RefCell<Option<Box<dyn Fn()>>>,
    /// Whether the page says it holds work that is not saved, and whether
    /// it was already told that the person wants its window closed.
    unsaved: Cell<bool>,
    told_leaving: Cell<bool>,
    /// Whether the window to pick a file in is showing for this page, and
    /// where the person said the next new file goes.
    picking: Cell<bool>,
    place: RefCell<Option<PathBuf>>,
    /// Says whether the app's window has the keyboard.
    holding: RefCell<Option<Box<dyn Fn() -> bool>>>,
    /// Whether changes to the workspaces are being passed on to watchers.
    following: Cell<bool>,
    /// This page's hold on the monitors, from when it first asks about them.
    screens: RefCell<Option<Rc<displays::Screens>>>,
    /// Passes changes to the sound on to watchers.
    hearing: RefCell<Option<sound::Hearing>>,
    /// The sound as last read. Null inside means nothing to play through.
    heard: RefCell<Option<Value>>,
    /// Passes changes to Bluetooth on to watchers.
    pairing: RefCell<Option<bluetooth::Following>>,
    /// Bluetooth as last read. Null inside means the computer has none.
    paired: RefCell<Option<Value>>,
    /// Whether a device is being connected for this page.
    connecting: Cell<bool>,
    /// Passes changes to Wi-Fi on to watchers.
    linking: RefCell<Option<wifi::Following>>,
    /// Wi-Fi as last read. Null inside means the computer has none.
    linked: RefCell<Option<Value>>,
    /// Whether a network is being joined for this page.
    joining: Cell<bool>,
    /// Hears from the agent how far a change to the software has come.
    pacing: RefCell<Option<gio::SignalSubscription>>,
    /// The change as last heard. Null while nothing is changing.
    pace: RefCell<Value>,
    /// Passes changes to the kept notifications on to watchers.
    noting: RefCell<Option<gio::FileMonitor>>,
    notification_bus: RefCell<Option<gio::OwnerId>>,
    /// Passes changes to what apps put in the bar on to watchers.
    itemizing: RefCell<Option<gio::FileMonitor>>,
    /// Watches the two folders that hold the idle times and being kept awake.
    resting: RefCell<Vec<gio::FileMonitor>>,
    /// Passes changes to what the person copied on to watchers.
    clipping: RefCell<Option<gio::FileMonitor>>,
    /// What was last said about them, so only a change is passed on.
    rested: RefCell<Option<Value>>,
    /// When each app's item was last given the chance to refresh.
    freshened: RefCell<HashMap<String, Instant>>,
    /// Hears how tall the page's content is.
    sizing: RefCell<Option<Fit>>,
    /// Hears where a popup's page drew its card.
    shaping: RefCell<Option<Shape>>,
    /// What the person has already been told was stopped, since the page loaded.
    warned: RefCell<HashSet<String>>,
    /// Takes the engine's connections to pass to the helper outside.
    bridge: RefCell<Option<gio::SocketService>>,
    backend: OnceCell<String>,
    events: RefCell<Option<crate::appdata::Listener>>,
    storing: Cell<usize>,
    /// The last processor reading and the load it gave.
    reading: Cell<Option<((u64, u64), f64)>>,
    watching: RefCell<Vec<Watch>>,
    /// Whether the once-a-second readings for watchers are running.
    ticking: Cell<bool>,
    /// The last reading sent, for a page that starts watching between two.
    latest: RefCell<Option<String>>,
    /// What the last look at a website found, for the app made of it next.
    looked: RefCell<Option<sites::Looked>>,
    /// The software this computer can install, once something asked for it.
    catalog: RefCell<Option<Rc<packages::Catalog>>>,
    /// The programs last listed, kept for the pictures asked for after.
    programs: RefCell<Option<Rc<Vec<programs::Program>>>>,
    /// Since when each running program has been without a window.
    settled: RefCell<running::Quiet>,
    /// The running programs as last told to pages, and those in the background.
    ran: RefCell<Option<Value>>,
    background: RefCell<Vec<items::Background>>,
    /// Passes programs starting and ending on to watchers.
    tracing: RefCell<Option<gio::FileMonitor>>,
    /// Looks again when the next program will have been without a window long enough.
    again: RefCell<Option<glib::SourceId>>,
    /// For a page that is an item's menu: the program the pressed item stands for.
    pressed: RefCell<String>,
    /// Whether the catalog is being read, and who waits for it.
    reading_catalog: Cell<bool>,
    readers: RefCell<Vec<Reader>>,
}

/// Hears the catalog once it is read, or `None` if it could not be.
type Reader = Box<dyn FnOnce(Option<&packages::Catalog>)>;

impl Desk {
    pub fn new(root: &Path, id: &str) -> Rc<Desk> {
        let store = Store::user().expect("expected a home directory for the person's answers");
        fs::create_dir_all(store.dir()).expect("expected to create the answers directory");
        Rc::new(Desk {
            id: id.to_owned(),
            root: root.to_owned(),
            apps: Apps::around(root),
            store,
            waiting: RefCell::default(),
            asking: RefCell::default(),
            wanted: Cell::default(),
            reviewing: Cell::default(),
            question: RefCell::default(),
            warning: RefCell::default(),
            closing: RefCell::default(),
            unsaved: Cell::default(),
            picking: Cell::default(),
            place: RefCell::default(),
            told_leaving: Cell::default(),
            holding: RefCell::default(),
            following: Cell::default(),
            screens: RefCell::default(),
            hearing: RefCell::default(),
            heard: RefCell::default(),
            pairing: RefCell::default(),
            paired: RefCell::default(),
            connecting: Cell::new(false),
            linking: RefCell::default(),
            linked: RefCell::default(),
            joining: Cell::new(false),
            pacing: RefCell::default(),
            pace: RefCell::default(),
            noting: RefCell::default(),
            notification_bus: RefCell::default(),
            itemizing: RefCell::default(),
            resting: RefCell::default(),
            rested: RefCell::default(),
            freshened: RefCell::default(),
            sizing: RefCell::default(),
            shaping: RefCell::default(),
            warned: RefCell::default(),
            bridge: RefCell::default(),
            backend: OnceCell::new(),
            events: RefCell::default(),
            storing: Cell::default(),
            reading: Cell::default(),
            watching: RefCell::default(),
            ticking: Cell::default(),
            looked: RefCell::default(),
            latest: RefCell::default(),
            catalog: RefCell::default(),
            programs: RefCell::default(),
            settled: RefCell::default(),
            ran: RefCell::default(),
            background: RefCell::default(),
            clipping: RefCell::default(),
            tracing: RefCell::default(),
            again: RefCell::default(),
            pressed: RefCell::default(),
            reading_catalog: Cell::default(),
            readers: RefCell::default(),
        })
    }

    /// Hands `then` the software this computer can install. The lists are
    /// read first if nothing has read them yet, or if something was
    /// installed, removed or listed since. Reading is done on another
    /// thread, and everyone who asked meanwhile hears of the one reading.
    fn software(self: &Rc<Self>, then: impl FnOnce(Option<&packages::Catalog>) + 'static) {
        let read = self.catalog.borrow().clone();
        if let Some(catalog) = read.as_ref().filter(|catalog| catalog.fresh()) {
            return then(Some(catalog));
        }
        self.readers.borrow_mut().push(Box::new(then));
        if self.reading_catalog.replace(true) {
            return;
        }
        let kept = read.map(|catalog| catalog.kept());
        let desk = self.clone();
        glib::spawn_future_local(async move {
            let load = gio::spawn_blocking(move || packages::Catalog::load(kept));
            let catalog = load.await.ok().map(Rc::new);
            desk.reading_catalog.set(false);
            desk.catalog.replace(catalog.clone());
            for then in desk.readers.take() {
                then(catalog.as_deref());
            }
        });
    }

    /// Shows the person the system's window to pick a file in, or with
    /// `saves` the one to save in, offering that name. The window is the
    /// file manager's or GTK's, not the page's: the page names no folder and
    /// learns of none. A picked file is read as one this app may be handed
    /// and takes the place of the one it held. A place to save in is kept
    /// for the text that follows, and only its name is said.
    fn pick(self: &Rc<Self>, saves: Option<&str>, request: &URISchemeRequest) {
        if !self.apps().ours(&self.id) {
            let message = "Only the desktop's own apps ask the person for a file.";
            return refuse(request, 403, "NotAllowedError", message);
        }
        let manifest = access::manifest(&self.root);
        if saves.is_some() && !manifest.edits.iter().any(|edits| edits == files::TEXT) {
            let message = format!("{} does not save files.", manifest.name);
            return refuse(request, 403, "NotAllowedError", &message);
        }
        let window = request.web_view().and_then(|view| view.root());
        let window = window.and_then(|root| root.downcast::<gtk::Window>().ok());
        let Some(window) = window.filter(|_| self.backend.get().is_none()) else {
            let message = "Only a window of the app asks the person for a file.";
            return refuse(request, 403, "NotAllowedError", message);
        };
        if self.picking.replace(true) {
            let message = "The person is already being asked for a file.";
            return refuse(request, 409, "InvalidStateError", message);
        }
        let dialog = gtk::FileDialog::new();
        dialog.set_modal(true);
        // It opens where the file the app holds is.
        let held = files::handed();
        let beside = held.as_ref().and_then(|held| held.path.parent());
        if let Some(folder) = beside {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let (desk, request) = (self.clone(), request.clone());
        let Some(name) = saves else {
            dialog.set_title(&format!("Open in {}", manifest.name));
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(&format!("What {} opens", manifest.name)));
            for kind in files::shown(&manifest) {
                filter.add_mime_type(kind);
            }
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            dialog.set_filters(Some(&filters));
            dialog.set_default_filter(Some(&filter));
            return dialog.open(Some(&window), gio::Cancellable::NONE, move |picked| {
                desk.picking.set(false);
                let path = picked.ok().and_then(|file| file.path());
                let Some(path) = path else {
                    return answer(&request, Value::Null);
                };
                match files::read(&path, &manifest) {
                    Ok(file) => {
                        let said = file.said();
                        files::hand(Ok(file));
                        answer(&request, said)
                    }
                    Err(why) => refuse(&request, 404, "NotReadableError", &why),
                }
            });
        };
        dialog.set_title("Save as");
        dialog.set_initial_name(Some(name));
        dialog.save(Some(&window), gio::Cancellable::NONE, move |picked| {
            desk.picking.set(false);
            let path = picked.ok().and_then(|file| file.path());
            let name = path.as_ref().and_then(|path| path.file_name());
            let name = name.and_then(|name| name.to_str()).map(str::to_owned);
            match (path, name) {
                (Some(path), Some(name)) => {
                    desk.place.replace(Some(path));
                    answer(&request, json!({ "name": name }))
                }
                _ => answer(&request, Value::Null),
            }
        });
    }

    /// Answers with the bytes of the file the person opened this app with,
    /// and of no other: the page names no file. It is never a page, and
    /// nothing made out of it may do anything.
    ///
    /// Asked with PUT it writes the page's text to that file, for an app
    /// that edits it. `over` writes also when something else changed the
    /// file since the page read it. Otherwise that is refused, for the
    /// page to ask the person first.
    fn opened(self: &Rc<Self>, name: &str, request: &URISchemeRequest) {
        let over = name == files::OVER;
        let handed = files::handed().filter(|_| self.apps().ours(&self.id));
        if request.http_method().as_deref() == Some("PUT") {
            let most = files::MOST as usize + 1;
            let body = request.http_body();
            let text = body.and_then(|body| {
                let mut text = Vec::new();
                // The engine hands the body over in pieces.
                while text.len() < most {
                    let piece = body.read_bytes(1 << 20, gio::Cancellable::NONE).ok()?;
                    if piece.is_empty() {
                        break;
                    }
                    text.extend_from_slice(&piece);
                }
                Some(text)
            });
            if name == files::NEW {
                // The place is used once, whatever comes of it.
                let place = self.place.take().filter(|_| self.apps().ours(&self.id));
                let made = place.ok_or_else(|| "The person chose no place to save in.".to_owned());
                let manifest = access::manifest(&self.root);
                let made = made
                    .and_then(|place| files::make(&place, &text.unwrap_or_default(), &manifest));
                return match made {
                    Ok(file) => {
                        let said = file.said();
                        files::hand(Ok(file));
                        files::seen();
                        answer(request, said)
                    }
                    Err(why) => refuse(request, 403, "NotAllowedError", &why),
                };
            }
            let saved = match (handed, text) {
                (Some(_), Some(text)) => files::save(&text, over),
                // A text with nothing in it comes with no body at all.
                (Some(_), None) => files::save(&[], over),
                _ => Err(files::Kept::Refused(
                    "This app was not opened with a file.".to_owned(),
                )),
            };
            return match saved {
                Ok(size) => answer(request, json!({ "size": size })),
                Err(files::Kept::Changed) => refuse(
                    request,
                    409,
                    "InvalidStateError",
                    "The file was changed by something else since it was opened.",
                ),
                Err(files::Kept::Refused(why)) => refuse(request, 403, "NotAllowedError", &why),
            };
        }
        let stream = handed.and_then(|handed| {
            let stream = gio::File::for_path(&handed.path).read(gio::Cancellable::NONE);
            Some((handed, stream.ok()?))
        });
        let Some((handed, stream)) = stream else {
            let message = "This app was not opened with a file.";
            return refuse(request, 404, "NotFoundError", message);
        };
        // From here on a change to the file by something else shows.
        files::seen();
        let size = handed
            .path
            .metadata()
            .map_or(handed.size, |about| about.len());
        let response = URISchemeResponse::new(&stream, size as i64);
        response.set_status(200, None);
        response.set_content_type(handed.kind);
        held(&response, SHUT);
        request.finish_with_response(&response);
    }

    /// Answers with the picture of the app inside a package, for an app the
    /// person lets see the software here. A picture never asks the person.
    fn icon(self: &Rc<Self>, package: &str, request: &URISchemeRequest) {
        let manifest = access::manifest(&self.root);
        let kind = access::SOFTWARE;
        if access::verdict(&self.store, &self.id, &manifest, kind) != Verdict::Run {
            let message = "This app may not see the software on this computer.";
            return refuse(request, 403, "NotAllowedError", message);
        }
        // A picture for a row in a list is asked for under `small/`.
        let (package, small) = match package.strip_prefix(SMALL) {
            Some(package) => (package.to_owned(), true),
            None => (package.to_owned(), false),
        };
        let request = request.clone();
        self.software(move |catalog| {
            let file = catalog.and_then(|catalog| catalog.icon(&package, small));
            match file.and_then(|file| Some((content_type(&file), fs::read(&file).ok()?))) {
                Some((kind, picture)) => send(&request, 200, kind, picture),
                None => {
                    let message = "There is no picture for that.";
                    refuse(&request, 404, "NotFoundError", message)
                }
            }
        });
    }

    /// The pictures that can go behind everything, and where the desktop
    /// keeps the person's choice of one.
    fn backgrounds() -> Option<(Vec<background::Picture>, PathBuf, PathBuf)> {
        let ours = place::shared(background::OURS)?;
        let theirs = background::theirs();
        let found = background::pictures(&ours, theirs.as_deref());
        Some((found, background::choice()?, ours))
    }

    /// A small copy of one of those pictures, for a page to show. It is
    /// made the first time it is asked for, away from the main loop, and
    /// kept.
    fn behind(self: &Rc<Self>, id: &str, request: &URISchemeRequest) {
        let manifest = access::manifest(&self.root);
        let kind = access::BACKGROUND;
        if access::verdict(&self.store, &self.id, &manifest, kind) != Verdict::Run {
            let message = "This app may not see the pictures that go behind everything.";
            return refuse(request, 403, "NotAllowedError", message);
        }
        let found = Self::backgrounds().and_then(|(found, ..)| {
            let picture = found.into_iter().find(|picture| picture.id == id)?;
            let kept = background::kept()?;
            Some((background::small(&kept, &picture.file)?, picture.file))
        });
        let Some((small, file)) = found else {
            let message = "There is no picture of that name.";
            return refuse(request, 404, "NotFoundError", message);
        };
        let request = request.clone();
        glib::spawn_future_local(async move {
            let made = gio::spawn_blocking(move || {
                if let Ok(kept) = fs::read(&small) {
                    return Some(kept);
                }
                let wide = background::SMALL;
                let picture = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(&file, wide, -1, true);
                let copy = picture
                    .ok()?
                    .save_to_bufferv("jpeg", &[("quality", "86")])
                    .ok()?;
                // Written beside its place and moved there, so a copy is never read half made.
                let next = small.with_extension(format!("{}.new", std::process::id()));
                let saved = fs::create_dir_all(small.parent()?)
                    .and_then(|()| fs::write(&next, &copy))
                    .and_then(|()| fs::rename(&next, &small));
                if saved.is_err() {
                    let _ = fs::remove_file(&next);
                }
                Some(copy)
            });
            match made.await.ok().flatten() {
                Some(copy) => send(&request, 200, "image/jpeg", copy),
                None => {
                    let message = "The desktop could not read that picture.";
                    refuse(&request, 500, "NotReadableError", message)
                }
            }
        });
    }

    /// Asks the desktop's agent to search the community's packages. The host
    /// has no network, and the agent is the one part that does.
    fn community(query: &str, request: &URISchemeRequest) {
        let away =
            "The desktop's agent is not running, so the community's packages cannot be searched.";
        let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return refuse(request, 503, "InvalidStateError", away);
        };
        let request = request.clone();
        bus.call(
            Some(jobs::NAME),
            jobs::PATH,
            jobs::CALLS,
            "Community",
            Some(&(query,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            20_000,
            gio::Cancellable::NONE,
            move |done| {
                let found = |reply: glib::Variant| {
                    let text = reply.child_value(0);
                    serde_json::from_str::<Value>(text.str()?).ok()
                };
                let mut error = match done.map(found) {
                    Ok(Some(rows)) => return answer(&request, rows),
                    Ok(None) => {
                        return refuse(
                            &request,
                            502,
                            "NetworkError",
                            "The search gave nothing the desktop could read.",
                        );
                    }
                    Err(error) => error,
                };
                let name = gio::DBusError::remote_error(&error);
                gio::DBusError::strip_remote_error(&mut error);
                match name.as_deref() {
                    Some(jobs::REFUSED) => {
                        refuse(&request, 403, "NotAllowedError", error.message())
                    }
                    Some(jobs::FAILED) => refuse(&request, 502, "NetworkError", error.message()),
                    _ => refuse(&request, 503, "InvalidStateError", away),
                }
            },
        );
    }

    /// Asks the desktop's agent to install or remove a package, and answers
    /// when it is done. The agent runs outside every app. It asks the person
    /// for their password, and without it nothing changes.
    fn change(method: &'static str, package: &str, request: &URISchemeRequest) {
        let away =
            "The desktop's agent is not running, so software cannot be installed or removed.";
        let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return refuse(request, 503, "InvalidStateError", away);
        };
        let request = request.clone();
        bus.call(
            Some(jobs::NAME),
            jobs::PATH,
            jobs::CALLS,
            method,
            Some(&(package,).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            // A download takes as long as it takes.
            i32::MAX,
            gio::Cancellable::NONE,
            move |done| {
                let Err(mut error) = done else {
                    return answer(&request, json!({}));
                };
                let name = gio::DBusError::remote_error(&error);
                gio::DBusError::strip_remote_error(&mut error);
                let said = error.message();
                match name.as_deref() {
                    Some(jobs::REFUSED) => refuse(&request, 403, "NotAllowedError", said),
                    Some(jobs::BUSY) => refuse(&request, 409, "InvalidStateError", said),
                    Some(jobs::FAILED) => refuse(&request, 500, "OperationError", said),
                    _ => refuse(&request, 503, "InvalidStateError", away),
                }
            },
        );
    }

    /// Answers with the picture of a program installed on this computer, for
    /// an app the person lets see which apps are installed. A picture never
    /// asks the person.
    fn picture(self: &Rc<Self>, program: &str, request: &URISchemeRequest) {
        let manifest = access::manifest(&self.root);
        // The bar draws the picture of a program that runs in the background.
        let sees = [
            "apps.list",
            access::RUNNING,
            "bar.items",
            access::SITES,
            access::COMMANDS,
        ];
        let may =
            |kind: &&str| access::verdict(&self.store, &self.id, &manifest, kind) == Verdict::Run;
        if !sees.iter().any(may) {
            let message = "This app may not see which apps are installed.";
            return refuse(request, 403, "NotAllowedError", message);
        }
        // An app's own picture is a file in its folder. A program's is the system's.
        let file = match valid(program) {
            true => {
                let own = self
                    .apps()
                    .root(program)
                    .and_then(|root| items::own(&root, access::manifest(&root).icon.as_ref()));
                own.map(|(file, _)| file)
            }
            false => {
                let known = self.programs.borrow().clone();
                let known = known.unwrap_or_else(|| Rc::new(programs::installed()));
                let found = known.iter().find(|known| known.id == program);
                found.and_then(|program| programs::picture(&program.icon))
            }
        };
        match file.and_then(|file| Some((content_type(&file), fs::read(&file).ok()?))) {
            Some((kind, picture)) => send(request, 200, kind, picture),
            None => refuse(
                request,
                404,
                "NotFoundError",
                "That program has no picture.",
            ),
        }
    }

    /// What an app or a program is called, if it is installed.
    fn called(&self, id: &str) -> Option<String> {
        match id.ends_with(programs::ENDING) {
            true => programs::find(id).map(|program| program.name),
            false => {
                let root = self.apps().root(id);
                let root = root.filter(|root| root.join("app.json").is_file());
                root.map(|root| access::manifest(&root).name)
            }
        }
    }

    /// Starts a program installed on this computer, in a service of its own.
    /// It is an ordinary program: it runs as the person, with the network
    /// and their files. It is started in the desktop's wrapper, where it
    /// cannot change the desktop or act for the person. A terminal the
    /// desktop knows starts as it always did.
    pub fn run_program(id: &str) -> Result<(), &'static str> {
        Self::run_program_with(id, None)
    }

    /// Starts the same way a program that is to open one address of the
    /// web: the person's browser, for a link in a website shown as an app.
    /// The address is a page's own words. It is one word of the command and
    /// nothing reads it on the way: the service manager is told to leave
    /// what looks like a setting's name in it alone.
    pub fn open_address(id: &str, address: &str) -> Result<(), &'static str> {
        match crate::site::host(address) {
            Some(_) => Self::run_program_with(id, Some(address)),
            None => Err("That is not an address of the web."),
        }
    }

    fn run_program_with(id: &str, address: Option<&str>) -> Result<(), &'static str> {
        let missing = "No program is installed under that name.";
        let failed = "The desktop could not start that program.";
        let program = programs::find(id).ok_or(missing)?;
        let moment = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let unit = programs::unit(id, moment.map_or(0, |since| since.as_millis()));
        // The wrapper lies beside this program. Without it nothing is
        // started: a program is never run unwrapped because wrapping failed.
        let wrapped = match wrap::plain(&program) {
            true => None,
            false => {
                let run = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
                let mine = wrap::folder(&run.filter(|run| run.is_absolute()).ok_or(failed)?, &unit);
                let wrapper = place::programs().ok_or(failed)?.join("wrap");
                // The folder is written into a line the service manager reads.
                let plain =
                    |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.');
                let mine = mine.into_os_string().into_string().map_err(|_| failed)?;
                (wrapper.is_file() && mine.bytes().all(plain))
                    .then_some((wrapper, mine))
                    .ok_or(failed)
                    .map(Some)?
            }
        };
        let mut command = std::process::Command::new("systemd-run");
        command
            .args(["--user", "--collect", "--quiet"])
            .arg(format!("--unit={unit}"))
            // Many programs start a second process and let the first end, as
            // Code does. The service lasts for as long as any of them runs.
            // Without this the helpers were stopped with the first process,
            // and the program died a moment after it started.
            .arg("--property=ExitType=cgroup")
            // Left to itself the service manager puts the person's settings
            // where a "$" stands in the command. An address could name any
            // of them and carry its value to a site.
            .args(address.map(|_| "--expand-environment=no"))
            // It opens on the desktop that started it. Left to the services'
            // shared environment it opens on whichever desktop set that last,
            // which is another one when this desktop runs in a window.
            .args(SCREEN.iter().filter_map(|name| {
                let value = std::env::var(name).ok().filter(|value| !value.is_empty())?;
                Some(format!("--setenv={name}={value}"))
            }))
            // How to draw here, for each kind of program that asks.
            .args(
                programs::TOLD
                    .iter()
                    .map(|(name, value)| format!("--setenv={name}={value}")),
            );
        if let Some(larger) = displays::text().and_then(programs::larger) {
            command.arg(format!("--setenv=QT_SCALE_FACTOR={larger}"));
        }
        // A program that speaks only X is shown at the screen's own pixels,
        // and has to be told how large to draw. It is told at every start,
        // so it follows the scale the monitor has now.
        if let Some(scale) = hyprland::monitors().as_deref().and_then(hyprland::scale) {
            let sized = programs::sized(scale);
            programs::tell(&sized);
            if let Some(steam) = &sized.steam {
                command.arg(format!("--setenv=STEAM_FORCE_DESKTOPUI_SCALING={steam}"));
            }
        }
        match &wrapped {
            // This start's sockets go when the last of its processes has.
            Some((wrapper, mine)) => command
                .arg(format!("--property=ExecStopPost=/usr/bin/rm -rf {mine}"))
                .arg("--")
                .args([
                    wrapper.as_os_str(),
                    mine.as_ref(),
                    id.as_ref(),
                    "--".as_ref(),
                ]),
            None => command.arg("--"),
        };
        let started = command.args(&program.command).args(address).spawn();
        let mut child = started.map_err(|_| failed)?;
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Answers with one package in full: what pacman's lists say, read on
    /// another thread, joined with what the catalog says.
    fn package(self: &Rc<Self>, package: String, request: &URISchemeRequest) {
        let (desk, request) = (self.clone(), request.clone());
        glib::spawn_future_local(async move {
            let name = package.clone();
            let details = gio::spawn_blocking(move || packages::details(&name)).await;
            let missing = "No package of that name is listed.";
            let Some(details) = details.ok().flatten() else {
                return refuse(&request, 404, "NotFoundError", missing);
            };
            desk.software(move |catalog| {
                match catalog.and_then(|catalog| catalog.info(&package, &details)) {
                    Some(info) => answer(&request, info),
                    None => refuse(&request, 404, "NotFoundError", missing),
                }
            });
        });
    }

    /// Whether the app asked for a see-through window in its manifest.
    pub fn glass(&self) -> bool {
        access::manifest(&self.root).glass
    }

    /// Where the app shows: as a tile, a panel or a bar.
    pub fn surface(&self) -> Surface {
        access::manifest(&self.root).surface
    }

    /// `close` takes the app's window away when its page asks.
    /// Whether a close the person asked for should wait for the page: it
    /// holds work that is not saved and has not been told yet. It is told
    /// once. A close asked for again, with no word from the page in
    /// between, goes through: no page keeps its window open.
    pub fn holds(&self) -> bool {
        let waits = self.unsaved.get() && !self.told_leaving.get();
        self.told_leaving.set(waits || self.told_leaving.get());
        waits
    }

    pub fn on_close(&self, close: impl Fn() + 'static) {
        self.closing.replace(Some(Box::new(close)));
    }

    /// `held` says whether the app's window has the keyboard now.
    pub fn on_keyboard(&self, held: impl Fn() -> bool + 'static) {
        self.holding.replace(Some(Box::new(held)));
    }

    /// `fit` hears how tall the page's content is, each time that changes.
    pub fn on_height(&self, fit: impl Fn(i32) + 'static) {
        self.sizing.replace(Some(Box::new(fit)));
    }

    /// Makes the page a popup's, which draws its own card. `reach` hears
    /// where the card is, as shares of the window, each time that changes.
    /// Call it before the page gets its view.
    pub fn on_shape(&self, reach: impl Fn([f64; 4]) + 'static) {
        self.shaping.replace(Some(Box::new(reach)));
    }

    /// Starts passing on how far a change to the software has come. The
    /// agent tells only the hosts that asked, and one that was started again
    /// has forgotten who did, so it is asked each time a page starts watching.
    fn follow(self: &Rc<Self>) {
        let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return;
        };
        let read = |text: glib::Variant| {
            let text = text.child_value(0);
            serde_json::from_str::<Value>(text.str()?).ok()
        };
        let heard = |desk: &Rc<Self>, now: Option<Value>| {
            desk.pace.replace(now.unwrap_or(Value::Null));
            desk.publish("packages.progress");
        };
        if self.pacing.borrow().is_none() {
            let desk = Rc::downgrade(self);
            let pacing = bus.subscribe_to_signal(
                Some(jobs::NAME),
                Some(jobs::CALLS),
                Some("Progress"),
                Some(jobs::PATH),
                None,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if let Some(desk) = desk.upgrade() {
                        heard(&desk, read(signal.parameters.clone()));
                    }
                },
            );
            self.pacing.replace(Some(pacing));
        }
        let desk = Rc::downgrade(self);
        bus.call(
            Some(jobs::NAME),
            jobs::PATH,
            jobs::CALLS,
            "Follow",
            None,
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            5_000,
            gio::Cancellable::NONE,
            move |done| {
                if let Some(desk) = desk.upgrade() {
                    // With no agent to ask, nothing is changing.
                    heard(&desk, done.ok().and_then(read));
                }
            },
        );
    }

    /// Starts passing changes to the kept notifications on to watchers.
    fn note(self: &Rc<Self>, banners: bool) {
        let Some(dir) = notes::dir().filter(|dir| notes::ready(dir).is_ok()) else {
            return;
        };
        // Opening history must never acquire the desktop's notification bus name.
        if banners && self.notification_bus.borrow().is_none() {
            self.notification_bus
                .replace(Some(bus::listen(dir.clone())));
        }
        if self.noting.borrow().is_some() {
            return;
        }
        let desk = Rc::downgrade(self);
        let monitor = surface::follow(&dir, Duration::from_millis(20), move || {
            if let Some(desk) = desk.upgrade() {
                desk.publish("notifications");
                desk.publish("notifications.history");
                desk.publish("drawer.unread");
            }
        });
        self.noting.replace(Some(monitor));
    }

    /// Where every app is: the desktop's own and the ones the person installed.
    fn apps(&self) -> &Apps {
        &self.apps
    }

    /// Starts passing on which programs run and which of them show a window.
    /// The kernel's folder of services says when one starts or ends, and
    /// Hyprland when a window opens or closes, so nothing is looked at in
    /// between.
    fn trace(self: &Rc<Self>) {
        let slice = running::slice();
        if self.tracing.borrow().is_some() || !slice.is_dir() {
            return;
        }
        let desk = Rc::downgrade(self);
        let monitor = surface::follow(&slice, Duration::from_millis(150), move || {
            if let Some(desk) = desk.upgrade() {
                desk.look();
            }
        });
        self.tracing.replace(Some(monitor));
        let desk = Rc::downgrade(self);
        hyprland::follow(move || {
            let Some(strong) = desk.upgrade() else { return };
            strong.look();
            // Hyprland can still list a window in the moment it announces
            // that it closed, so it is asked once more a second later.
            let desk = desk.clone();
            glib::timeout_add_local_once(Duration::from_secs(1), move || {
                if let Some(desk) = desk.upgrade() {
                    desk.look();
                }
            });
        });
        self.look();
    }

    /// Looks at which programs run and which show a window, and tells the
    /// pages that watch if that has changed.
    fn look(self: &Rc<Self>) {
        let starts = running::starts(&running::slice());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let now = now.map_or(0, |since| since.as_millis());
        // If Hyprland cannot be asked, nothing is said to be in the background.
        let (quiet, next) = match running::showing() {
            Some(showing) => self.settled.borrow_mut().look(&starts, &showing, now),
            None => Default::default(),
        };
        let listed = self.programs.borrow().clone();
        let mut all = listed.unwrap_or_else(|| Rc::new(programs::installed()));
        // A program installed since the list was read is not in it.
        let unknown = |start: &running::Start| running::program(&start.unit, &all).is_none();
        if starts.iter().any(unknown) {
            all = Rc::new(programs::installed());
        }
        let list = running::list(&starts, &quiet, &all);
        self.programs.replace(Some(all));
        let hidden = |each: &Value| {
            let text = |part: &str| each[part].as_str().map(str::to_owned);
            (each["background"] == true).then(|| {
                let (start, name) = (text("start"), text("name"));
                (
                    start.unwrap_or_default(),
                    text("program"),
                    name.unwrap_or_default(),
                )
            })
        };
        let background: Vec<items::Background> = list
            .as_array()
            .map(|list| list.iter().filter_map(hidden).collect())
            .unwrap_or_default();
        if let Some(waiting) = self.again.take() {
            waiting.remove();
        }
        if let Some(next) = next {
            let desk = Rc::downgrade(self);
            let wait = next + Duration::from_millis(50);
            let timer = glib::timeout_add_local_once(wait, move || {
                if let Some(desk) = desk.upgrade() {
                    // This timer has run, and is not one to take back.
                    desk.again.take();
                    desk.look();
                }
            });
            self.again.replace(Some(timer));
        }
        let changed = self.ran.borrow().as_ref() != Some(&list);
        let moved = *self.background.borrow() != background;
        self.ran.replace(Some(list));
        self.background.replace(background);
        if changed {
            self.publish("programs.running");
        }
        if moved {
            self.publish("bar.items");
        }
    }

    /// Starts passing changes to what apps put in the bar on to watchers,
    /// and waking the apps whose items ask to be kept fresh. Whoever shows
    /// the items does both.
    /// Starts passing changes to what the person copied on to watchers.
    fn clip(self: &Rc<Self>) {
        if self.clipping.borrow().is_some() {
            return;
        }
        let Some(dir) = clips::dir().filter(|dir| clips::ready(dir).is_ok()) else {
            return;
        };
        let desk = Rc::downgrade(self);
        let monitor = surface::follow(&dir, Duration::from_millis(20), move || {
            if let Some(desk) = desk.upgrade() {
                desk.publish("clips");
            }
        });
        self.clipping.replace(Some(monitor));
    }

    /// Sends the small copy of a picture the person copied, to an app that
    /// may see what they copied.
    fn copied(&self, id: &str, request: &URISchemeRequest) {
        let manifest = access::manifest(&self.root);
        let kind = access::CLIPBOARD;
        if access::verdict(&self.store, &self.id, &manifest, kind) != Verdict::Run {
            let message = "This app may not see what you copied.";
            return refuse(request, 403, "NotAllowedError", message);
        }
        match clips::dir().and_then(|dir| clips::picture(&dir, id)) {
            Some(copy) => send(request, 200, "image/png", copy),
            None => refuse(
                request,
                404,
                "NotFoundError",
                "There is no picture of that name.",
            ),
        }
    }

    /// Follows the idle times and being kept awake, whoever changes them:
    /// this app, another one, or the person by hand.
    fn rest(self: &Rc<Self>) {
        if !self.resting.borrow().is_empty() {
            return;
        }
        let folders = [
            idle::choice().and_then(|state| Some(state.parent()?.to_owned())),
            idle::run(),
        ];
        for folder in folders.into_iter().flatten() {
            if fs::create_dir_all(&folder).is_err() {
                continue;
            }
            let desk = Rc::downgrade(self);
            let monitor = surface::watch(&folder, move || {
                let Some(desk) = desk.upgrade() else { return };
                // Other things are kept in these folders too.
                let now = idle::value(&idle::now());
                if desk.rested.borrow().as_ref() != Some(&now) {
                    desk.publish("awake");
                }
            });
            self.resting.borrow_mut().push(monitor);
        }
    }

    fn itemize(self: &Rc<Self>) {
        if self.itemizing.borrow().is_some() {
            return;
        }
        let Some(dir) = items::dir().filter(|dir| items::ready(dir).is_ok()) else {
            return;
        };
        let desk = Rc::downgrade(self);
        let monitor = surface::follow(&dir, Duration::from_millis(20), move || {
            if let Some(desk) = desk.upgrade() {
                desk.publish("bar.items");
            }
        });
        self.itemizing.replace(Some(monitor));
        self.freshen();
        let desk = Rc::downgrade(self);
        glib::timeout_add_seconds_local(30, move || match desk.upgrade() {
            Some(desk) => {
                desk.freshen();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    /// Loads the refresh page of every allowed item whose time has come. It
    /// runs unseen in the app's own sandbox, sets its text and is stopped.
    fn freshen(&self) {
        for (app, manifest) in items::allowed(&self.store, self.apps()) {
            let Some((_, every)) = manifest.item.and_then(|item| item.refresh) else {
                continue;
            };
            let due = |last: &Instant| last.elapsed() >= Duration::from_secs(every);
            if self.freshened.borrow().get(&app).is_none_or(due) {
                self.freshened
                    .borrow_mut()
                    .insert(app.clone(), Instant::now());
                let _ = self.start(&app, &["refresh"]);
            }
        }
        // An item the person turns off and on again is refreshed again at once.
        let allowed = items::allowed(&self.store, self.apps());
        let kept = |app: &String, _: &mut Instant| allowed.iter().any(|(id, _)| id == app);
        self.freshened.borrow_mut().retain(kept);
    }

    /// Starts another app, or one of its parts. The page names it, and the
    /// host does the starting.
    fn start(&self, app: &str, part: &[&str]) -> Result<(), &'static str> {
        let root = self.apps().root(app);
        if !root.is_some_and(|root| match part.is_empty() {
            // A website or a command has no page of its own to start with.
            true => root.join("index.html").is_file() || access::manifest(&root).made(),
            false => root.join("app.json").is_file(),
        }) {
            return Err("No app is installed under that name.");
        }
        let home = place::programs().ok_or("The desktop is not installed.")?;
        let started = std::process::Command::new(home.join(START))
            .arg(app)
            .args(part)
            .env("CLBR_HOME", home)
            .spawn();
        let mut child = started.map_err(|_| "The desktop could not start that app.")?;
        // Collected off the main loop, so the page's answer does not wait for it.
        std::thread::spawn(move || child.wait());
        Ok(())
    }

    /// Looks a website up for its name and picture, and answers when that
    /// is done. This host has no network of its own, and a stranger's page
    /// is not read in it: the look runs as a program in a service of its
    /// own, which ends with the look and is ended if it does not.
    fn look_up(self: &Rc<Self>, address: String, request: &URISchemeRequest) {
        let failed = "The desktop could not look the site up.";
        let Ok(program) = std::env::current_exe() else {
            return refuse(request, 500, "NotReadableError", failed);
        };
        let mut command: Vec<std::ffi::OsString> = [
            "systemd-run",
            "--user",
            "--wait",
            "--pipe",
            "--collect",
            "--quiet",
            // An address may hold a "$", which is not a setting to fill in.
            "--expand-environment=no",
            "--property=NoNewPrivileges=yes",
            "--property=RuntimeMaxSec=45",
            "--setenv=GDK_BACKEND=wayland",
        ]
        .map(Into::into)
        .into();
        command.extend(SCREEN.iter().filter_map(|name| {
            let value = std::env::var(name).ok().filter(|value| !value.is_empty())?;
            Some(format!("--setenv={name}={value}").into())
        }));
        command.extend([program.into_os_string(), "--look".into(), (&address).into()]);
        let command: Vec<&std::ffi::OsStr> = command.iter().map(|word| word.as_os_str()).collect();
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let Ok(looking) = gio::Subprocess::newv(&command, flags) else {
            return refuse(request, 500, "NotReadableError", failed);
        };
        let (desk, request) = (Rc::downgrade(self), request.clone());
        looking.communicate_utf8_async(None, gio::Cancellable::NONE, move |said| {
            let said = said.ok().and_then(|(said, _)| said).unwrap_or_default();
            let found = match said.trim().is_empty() {
                true => Err("The site took too long to answer.".to_owned()),
                false => sites::looked(&address, &said),
            };
            let found = match found {
                Ok(found) => found,
                Err(why) => return refuse(&request, 502, "NetworkError", &why),
            };
            let picture = found
                .icon
                .as_ref()
                .map(|icon| format!("data:image/png;base64,{}", glib::base64_encode(icon)));
            answer(
                &request,
                json!({ "address": found.address, "host": site::host(&found.address),
                    "name": found.name, "picture": picture, "also": found.also }),
            );
            if let Some(desk) = desk.upgrade() {
                desk.looked.replace(Some(found));
            }
        });
    }

    /// Asks the person's shell whether it finds the program a command
    /// starts, and answers with what the look found when it does, or when
    /// there is no telling. The shell runs as it does in a terminal the
    /// person opens: in a service of its own, with their own settings.
    fn find_command(found: commands::Looked, request: &URISchemeRequest) {
        let Some(program) = found.program.clone() else {
            return answer(request, found.said());
        };
        let shell = std::env::var("SHELL").ok();
        let shell = shell.filter(|shell| Path::new(shell).is_absolute());
        let shell = shell.unwrap_or_else(|| "/bin/sh".into());
        let asks = commands::asks(&program);
        let command = [
            "systemd-run",
            "--user",
            "--wait",
            "--pipe",
            "--collect",
            "--quiet",
            "--expand-environment=no",
            "--property=RuntimeMaxSec=10",
            "--",
            &shell,
            "-i",
            "-c",
            &asks,
        ]
        .map(std::ffi::OsStr::new);
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let Ok(asking) = gio::Subprocess::newv(&command, flags) else {
            return answer(request, found.said());
        };
        let request = request.clone();
        asking.communicate_utf8_async(None, gio::Cancellable::NONE, move |said| {
            let said = said.ok().and_then(|(said, _)| said).unwrap_or_default();
            match commands::answered(&said) {
                Some(false) => {
                    let name = command::bare(&program);
                    let message = format!(
                        "Your shell did not find {name}. Install it first, or check the spelling."
                    );
                    refuse(&request, 404, "NotFoundError", &message);
                }
                _ => answer(&request, found.said()),
            }
        });
    }

    /// Opens what the launcher or another app names: a program, an app's
    /// tile, or, for an app that shows nowhere but in the bar, the card
    /// under its item.
    fn launch(self: &Rc<Self>, app: &str) -> Result<(), &'static str> {
        if app.ends_with(programs::ENDING) {
            return Self::run_program(app);
        }
        let root = self.apps().root(app);
        let card = root.is_some_and(|root| access::manifest(&root).opens() == Some("popup"));
        if !card {
            return self.start(app, &[]);
        }
        // The card hangs from the bar, so the app has to have its place there.
        let allowed = items::allowed(&self.store, self.apps());
        match allowed.iter().any(|(id, _)| id == app) {
            true => self.popup(app, "opens", EDGE, ""),
            false => Err(
                "That app shows in the bar, and you have not let it in there. System lists what each app may do.",
            ),
        }
    }

    /// Opens the page an app's item leads to. The desktop's host shows it,
    /// which takes no starting. Without the host, the page starts in a
    /// service of its own.
    fn popup(
        self: &Rc<Self>,
        app: &str,
        page: &'static str,
        at: u32,
        about: &str,
    ) -> Result<(), &'static str> {
        // Without the desktop's host an app shows its own card. A menu is
        // told which item was pressed, which only the host passes on.
        let alone = move |desk: &Desk, app: &str| match page {
            "opens" => desk.start(app, &["popup", &at.to_string()]),
            _ => Err("The desktop's host is not running, so the menu cannot be shown."),
        };
        let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
            return alone(self, app);
        };
        let (desk, name) = (self.clone(), app.to_owned());
        bus.call(
            Some(HOST),
            HOST_PATH,
            HOST_CALLS,
            "Popup",
            Some(&(app, page, at as i32, about).to_variant()),
            None,
            gio::DBusCallFlags::NO_AUTO_START,
            2000,
            gio::Cancellable::NONE,
            move |reply| {
                let Err(error) = reply else { return };
                let absent = matches!(
                    error.kind::<gio::DBusError>(),
                    Some(gio::DBusError::ServiceUnknown | gio::DBusError::NameHasNoOwner)
                );
                match absent.then(|| alone(&desk, &name)) {
                    Some(Ok(())) => {}
                    Some(Err(why)) => eprintln!("{name} was not opened: {why}"),
                    None => eprintln!("The desktop's host did not open {name}: {error}"),
                }
            },
        );
        Ok(())
    }

    /// Tells the page, an item's menu, which item was pressed: the start of
    /// the program it stands for, or nothing for an app's one item. False
    /// if the page had been told the same.
    pub fn press(&self, about: &str) -> bool {
        if *self.pressed.borrow() == about {
            return false;
        }
        self.pressed.replace(about.to_owned());
        self.publish("bar.pressed");
        true
    }

    /// What the person knows this app as.
    pub fn name(&self) -> String {
        access::manifest(&self.root).name
    }

    /// Where answers are kept. They can change while the app runs.
    pub fn answers(&self) -> &Path {
        self.store.dir()
    }

    /// `show` puts a card to the person, or takes it away with `None`.
    /// The answer comes back through `answer`.
    pub fn on_question(&self, show: impl Fn(Option<&Card>) + 'static) {
        self.question.replace(Some(Box::new(show)));
    }

    /// `show` tells the person what the desktop stopped.
    pub fn on_warning(&self, show: impl Fn(&str, Option<Remedy>) + 'static) {
        self.warning.replace(Some(Box::new(show)));
    }

    /// Says what was stopped, once for each thing while the page lasts.
    fn warn(&self, kind: &'static str, manifest: &access::Manifest) {
        let words = access::wording(kind, manifest).unwrap_or_else(|| kind.to_owned());
        let listed = manifest.access.iter().any(|listed| listed == kind);
        let (why, remedy) = match (listed, access::kept_to(kind).is_some()) {
            (false, _) => ("which it never asked for. The desktop stopped it.", None),
            (true, true) => ("which only the desktop's own apps may do.", None),
            (true, false) => ("which you have turned off.", Some(Remedy::Review)),
        };
        self.say(
            kind,
            &format!("{} tried to {words}, {why}", manifest.name),
            remedy,
        );
    }

    /// Puts a line in the notice, unless this page was already told the same.
    fn say(&self, about: &str, text: &str, remedy: Option<Remedy>) {
        if !self.warned.borrow_mut().insert(about.to_owned()) {
            return;
        }
        if let Some(show) = self.warning.borrow().as_ref() {
            show(text, remedy);
        }
    }

    /// The page's policy stopped a request to somewhere the manifest does not list.
    fn blocked(&self, address: &str) {
        let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
        let plain = |c: &char| c.is_ascii_alphanumeric() || ".-:[]".contains(*c);
        let site: String = rest.chars().take_while(plain).take(80).collect();
        self.unlisted(&site);
    }

    fn unlisted(&self, site: &str) {
        let name = self.name();
        let text = format!(
            "{name} tried to reach {site}, which its app.json does not list. The desktop stopped it."
        );
        self.say(&format!("site {site}"), &text, None);
    }

    /// Listens inside the app's own empty network for the engine's
    /// connections. Returns the address the engine should use as its proxy.
    fn listen(self: &Rc<Self>) -> Option<String> {
        let local = gio::InetAddress::new_loopback(gio::SocketFamily::Ipv4);
        let service = gio::SocketService::new();
        let bound = service.add_address(
            &gio::InetSocketAddress::new(&local, 0),
            gio::SocketType::Stream,
            gio::SocketProtocol::Tcp,
            None::<&glib::Object>,
        );
        let port = bound
            .ok()?
            .downcast::<gio::InetSocketAddress>()
            .ok()?
            .port();
        let desk = self.clone();
        service.connect_incoming(move |_, page, _| {
            glib::spawn_future_local(desk.clone().relay(page.clone()));
            true
        });
        self.bridge.replace(Some(service));
        Some(format!("http://127.0.0.1:{port}"))
    }

    /// Whether the person still has to answer. Puts the card up if it is not.
    fn undecided(self: &Rc<Self>, kind: &'static str) -> bool {
        if self.backend.get().is_some() {
            return false;
        }
        if self.store.state(&self.id, kind) != State::Ask {
            return false;
        }
        if !self.asking.borrow().contains(&kind) {
            self.wanted.set(true);
            self.settle();
        }
        self.asking.borrow().contains(&kind)
    }

    /// Passes one connection from the engine to the helper outside, which
    /// decides whether to open it, and tells the person if it does not.
    async fn relay(self: Rc<Self>, page: gio::SocketConnection) {
        let Some(request) = head(&page.input_stream()).await else {
            return;
        };
        let site = net::target(&String::from_utf8_lossy(&request));
        let site = site.map_or_else(|| "a site".to_owned(), |site| net::name(&site));
        // The engine waits with the page while the person decides.
        while self.undecided(access::NETWORK) {
            glib::timeout_future(Duration::from_millis(300)).await;
        }
        let reply = match self.forward(request).await {
            Some((reply, helper)) => Some((reply, helper)),
            None => {
                let text = format!(
                    "{} could not reach {site}: the desktop's network service is not running.",
                    self.name()
                );
                self.say("no helper", &text, None);
                None
            }
        };
        let priority = glib::Priority::DEFAULT;
        let Some((reply, helper)) = reply else {
            let refusal = b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n".to_vec();
            let _ = page
                .output_stream()
                .write_all_future(refusal, priority)
                .await;
            return;
        };
        let text = String::from_utf8_lossy(&reply).into_owned();
        let opened = text.starts_with("HTTP/1.1 200");
        let why = text
            .lines()
            .find_map(|line| line.strip_prefix("X-Clbr-Refused: "));
        let name = self.name();
        match why {
            _ if opened => {}
            Some("off") => self.warn(access::NETWORK, &access::manifest(&self.root)),
            Some("ask") => {}
            Some("local") => self.say(
                &format!("local {site}"),
                &format!(
                    "{name} tried to reach {site}, which leads to this computer or the network \
                     around it. The desktop stopped it."
                ),
                None,
            ),
            Some("unknown" | "unreachable") => self.say(
                &format!("down {site}"),
                &format!("{name} could not reach {site}. Check the internet connection."),
                None,
            ),
            _ => self.unlisted(&site),
        }
        if page
            .output_stream()
            .write_all_future(reply, priority)
            .await
            .is_err()
            || !opened
        {
            return;
        }
        // Bytes pass both ways untouched until either side is done.
        let flags = gio::OutputStreamSpliceFlags::NONE;
        let out = helper
            .output_stream()
            .splice_future(&page.input_stream(), flags, priority);
        let back = page
            .output_stream()
            .splice_future(&helper.input_stream(), flags, priority);
        let end = {
            let (page, helper) = (page.clone(), helper.clone());
            move || {
                let _ = page.socket().shutdown(true, true);
                let _ = helper.socket().shutdown(true, true);
            }
        };
        glib::spawn_future_local({
            let end = end.clone();
            async move {
                let _ = out.await;
                end();
            }
        });
        let _ = back.await;
        end();
    }

    /// Sends a request head to the helper and returns the head of its reply.
    async fn forward(&self, request: Vec<u8>) -> Option<(Vec<u8>, gio::SocketConnection)> {
        let socket = std::env::var_os(HELPER)?;
        let address = gio::UnixSocketAddress::new(Path::new(&socket));
        let client = gio::SocketClient::new();
        let mut helper = None;
        // The helper starts beside the app and may be a moment behind it.
        for _ in 0..8 {
            helper = client.connect_future(&address).await.ok();
            if helper.is_some() {
                break;
            }
            glib::timeout_future(Duration::from_millis(250)).await;
        }
        let helper = helper?;
        // The helper is told whose tunnel this is. The page has no say in it.
        let mut named = format!("app {}\n", self.id).into_bytes();
        named.extend(request);
        let sent = helper
            .output_stream()
            .write_all_future(named, glib::Priority::DEFAULT);
        sent.await.ok()?;
        let reply = head(&helper.input_stream()).await?;
        Some((reply, helper))
    }

    /// The person asked to see every answer for this app again.
    pub fn review(self: &Rc<Self>) {
        self.reviewing.set(true);
        self.settle();
    }

    fn call(self: &Rc<Self>, name: &str, request: &URISchemeRequest) {
        if self.backend.get().is_some()
            && self.store.state(&self.id, access::BACKEND) != State::Allowed
        {
            return refuse(
                request,
                403,
                "NotAllowedError",
                "Background execution is off.",
            );
        }
        // With no window, nobody sees who is asking. A script there gets
        // only what `access::UNSEEN` names, whatever the app was allowed.
        if self.backend.get().is_some()
            && let Some(kind) = kept_from_unseen(name)
        {
            let manifest = access::manifest(&self.root);
            let words = access::wording(kind, &manifest).unwrap_or_else(|| kind.to_owned());
            let text = format!(
                "{} tried to {words} while it had no window open. Only a window of the app may do that. The desktop stopped it.",
                manifest.name
            );
            self.say(&format!("unseen {kind}"), &text, None);
            return refuse(
                request,
                403,
                "NotAllowedError",
                "A background script may not use this. Call it from a window of the app.",
            );
        }
        if name.strip_prefix(WATCH).unwrap_or(name) == "drawer.unread"
            && !crate::sidebar::badge_reader(&self.root)
        {
            return refuse(
                request,
                403,
                "NotAllowedError",
                "Only the bar and drawer can read badges.",
            );
        }
        if let Some(value) = name.strip_prefix(WATCH) {
            return self.watch(value, request);
        }
        if let Some(package) = name.strip_prefix(ICON) {
            return self.icon(package, request);
        }
        if let Some(program) = name.strip_prefix(PICTURE) {
            return self.picture(program, request);
        }
        if let Some(id) = name.strip_prefix(BEHIND) {
            return self.behind(id, request);
        }
        if let Some(id) = name.strip_prefix(COPIED) {
            return self.copied(id, request);
        }
        if name == files::OPENED || name == files::OVER || name == files::NEW {
            return self.opened(name, request);
        }
        let Some(kind) = needs(name) else {
            let message = format!("The desktop has no call named {name}.");
            return refuse(request, 404, "NotFoundError", &message);
        };
        if request.http_method().as_deref() != Some("POST") {
            return refuse(request, 405, "TypeError", "Desktop calls use POST.");
        }
        let input = request
            .http_body()
            .and_then(|body| body.read_bytes(1 << 16, gio::Cancellable::NONE).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        match kind {
            None => self.run(name, &input, request),
            Some(_) if self.waiting.borrow().len() >= PATIENCE => {
                let message = "The desktop is still waiting for the person's answer.";
                refuse(request, 403, "NotAllowedError", message);
            }
            Some(kind) => {
                let call = (kind, name.to_owned(), input, request.clone());
                self.waiting.borrow_mut().push(call);
                self.settle();
            }
        }
    }

    /// A request to watch a value is held like a call until the answers allow it.
    fn watch(self: &Rc<Self>, name: &str, request: &URISchemeRequest) {
        let Some(part) = part(name).filter(|part| part.value) else {
            let message = format!("The desktop has no value named {name}.");
            return refuse(request, 404, "NotFoundError", &message);
        };
        // Pages that stopped watching no longer count against this one.
        self.watching.borrow_mut().retain(|watch| !watch.gone());
        let held = self.waiting.borrow().len() + self.watching.borrow().len();
        match part.access {
            None => self.open(part, request),
            Some(_) if held >= PATIENCE => {
                let message = "This app is watching or waiting for too much at once.";
                refuse(request, 403, "NotAllowedError", message);
            }
            Some(kind) => {
                let call = (kind, format!("{WATCH}{name}"), Value::Null, request.clone());
                self.waiting.borrow_mut().push(call);
                self.settle();
            }
        }
    }

    /// Answers with a stream that stays open: the value now, then one line
    /// for each change.
    fn open(self: &Rc<Self>, part: &'static Part, request: &URISchemeRequest) {
        if part.name == "events" && self.events.borrow().is_none() {
            let weak = Rc::downgrade(self);
            let listener = crate::appdata::Listener::listen(&self.id, move |data| {
                let Some(desk) = weak.upgrade() else { return };
                if desk.store.state(&desk.id, access::BACKEND) != State::Allowed {
                    return;
                }
                let line = format!("{}\n", json!({"value":data}));
                desk.watching.borrow_mut().retain_mut(|w| {
                    if w.part.name != "events" || w.paused {
                        return true;
                    }
                    w.last.clear();
                    !w.gone() && w.send(&line)
                });
            });
            let Ok(listener) = listener else {
                return refuse(
                    request,
                    500,
                    "NotReadableError",
                    "Cannot listen for app events.",
                );
            };
            self.events.replace(Some(listener));
        }
        let link = UnixStream::pair().and_then(|(out, page)| {
            // A page that stops reading must never hold the desktop up.
            out.set_nonblocking(true)?;
            let socket =
                gio::Socket::from_fd(OwnedFd::from(page)).map_err(std::io::Error::other)?;
            Ok((out, socket.connection_factory_create_connection()))
        });
        let Ok((out, link)) = link else {
            let message = "The desktop could not open a line to this app.";
            return refuse(request, 500, "NotReadableError", message);
        };
        let response = URISchemeResponse::new(&link.input_stream(), -1);
        response.set_status(200, None);
        response.set_content_type("application/x-ndjson");
        held(&response, SHUT);
        request.finish_with_response(&response);
        let mut watch = Watch {
            part,
            out,
            _link: link,
            page: request.downgrade(),
            last: String::new(),
            paused: false,
        };
        if part.name == "events" {
            self.watching.borrow_mut().push(watch);
            return;
        }
        if part.name != "system.stats" {
            self.watching.borrow_mut().push(watch);
            // The compositor says when workspaces change. One line to it serves every watcher.
            if part.name == "workspaces" && !self.following.replace(true) {
                let desk = self.clone();
                hyprland::follow(move || desk.publish("workspaces"));
            }
            if part.name == "displays" {
                // A monitor's brightness can be changed on the monitor itself,
                // so it is asked for again each time a page starts watching.
                self.screens().look();
            }
            if part.name == "sound" && self.hearing.borrow().is_none() {
                let desk = Rc::downgrade(self);
                let hearing = sound::follow(move |level| {
                    let Some(desk) = desk.upgrade() else { return };
                    desk.heard.replace(Some(level.unwrap_or(Value::Null)));
                    desk.publish("sound");
                    desk.quiet();
                });
                self.hearing.replace(Some(hearing));
            }
            if part.name == "bluetooth" && self.pairing.borrow().is_none() {
                let desk = Rc::downgrade(self);
                let pairing = bluetooth::follow(move |now| {
                    let Some(desk) = desk.upgrade() else { return };
                    desk.paired.replace(Some(now.unwrap_or(Value::Null)));
                    desk.publish("bluetooth");
                    desk.quiet();
                });
                self.pairing.replace(Some(pairing));
            }
            if part.name == "wifi" && self.linking.borrow().is_none() {
                let desk = Rc::downgrade(self);
                let linking = wifi::follow(move |now| {
                    let Some(desk) = desk.upgrade() else { return };
                    desk.linked.replace(Some(now.unwrap_or(Value::Null)));
                    desk.publish("wifi");
                    desk.quiet();
                });
                self.linking.replace(Some(linking));
            }
            if part.name == "drawer.unread" && self.id == "bar" {
                self.note(false);
            }
            if matches!(part.name, "notifications" | "notifications.history") {
                self.note(part.name == "notifications");
            }
            if part.name == "awake" {
                self.rest();
            }
            if part.name == "clips" {
                self.clip();
            }
            if part.name == "bar.items" {
                self.itemize();
            }
            if matches!(part.name, "bar.items" | "programs.running") {
                self.trace();
            }
            if part.name == "packages.progress" {
                self.follow();
            }
            return self.publish(part.name);
        }
        // Readings come once a second for everyone. A page that joins
        // between two starts with the last one.
        if let Some(line) = self.latest.borrow().as_ref() {
            watch.send(line);
        }
        self.watching.borrow_mut().push(watch);
        self.tick();
    }

    /// The value now, or `None` when there is nothing to say yet.
    fn value(&self, name: &str) -> Option<Value> {
        match name {
            "system.stats" => {
                let now = read("/proc/stat").as_deref().and_then(system::ticks)?;
                let before = self.reading.replace(Some((now, 0.0)));
                // Load needs two readings, so the first one says nothing.
                let (before, last) = before?;
                let load = system::load(before, now).unwrap_or(last);
                self.reading.set(Some((now, load)));
                Some(stats(load))
            }
            "access.list" => {
                let apps = self.apps();
                Some(access::list(&self.store, apps))
            }
            "workspaces" => hyprland::workspaces(),
            "sound" => self.heard.borrow().clone(),
            "awake" => {
                let now = idle::value(&idle::now());
                self.rested.replace(Some(now.clone()));
                Some(now)
            }
            "bluetooth" => self.paired.borrow().clone(),
            "keys" => keys::now(|id| self.called(id)).ok(),
            "wifi" => self.linked.borrow().clone(),
            "displays" => self.screens.borrow().as_ref()?.value(),
            "notifications" => notes::dir().map(|dir| notes::list(&dir)),
            "notifications.history" => notes::dir().map(|dir| notes::history(&dir)),
            "drawer.unread" => Some(crate::sidebar::unread(&self.id, &self.store, self.apps())),
            "clips" => clips::dir().map(|dir| clips::list(&dir, &format!("/desktop/{COPIED}"))),
            "packages.progress" => Some(self.pace.borrow().clone()),
            "bar.items" => items::dir()
                .map(|dir| items::list(&self.store, self.apps(), &dir, &self.background.borrow())),
            "programs.running" => self.ran.borrow().clone(),
            "bar.pressed" => Some(match self.pressed.borrow().as_str() {
                "" => json!({}),
                start => json!({ "start": start }),
            }),
            _ => None,
        }
    }

    /// Sends a value to every page watching it, if it has changed for that page.
    pub fn publish(&self, name: &str) {
        self.watching.borrow_mut().retain(|watch| !watch.gone());
        if !self.watching.borrow().iter().any(|w| w.part.name == name) {
            return;
        }
        let Some(value) = self.value(name) else {
            return;
        };
        let line = format!("{}\n", json!({ "value": value }));
        let mut watching = self.watching.borrow_mut();
        watching.retain_mut(|watch| watch.part.name != name || watch.paused || watch.send(&line));
        if name == "system.stats" {
            self.latest.replace(Some(line));
        }
    }

    /// Takes a reading every second for as long as a page watches them.
    fn tick(self: &Rc<Self>) {
        if self.ticking.replace(true) {
            return;
        }
        // Load needs two readings. The second follows a moment after the first.
        self.publish("system.stats");
        let desk = self.clone();
        glib::timeout_add_local_once(Duration::from_millis(250), move || {
            desk.publish("system.stats");
        });
        let desk = self.clone();
        glib::timeout_add_local(Duration::from_secs(1), move || {
            desk.publish("system.stats");
            let watched = |w: &Watch| w.part.name == "system.stats";
            if desk.watching.borrow().iter().any(watched) {
                return glib::ControlFlow::Continue;
            }
            desk.ticking.set(false);
            desk.latest.take();
            glib::ControlFlow::Break
        });
    }

    /// This page's hold on the monitors, made when first needed. It says
    /// when they change.
    fn screens(self: &Rc<Self>) -> Rc<displays::Screens> {
        if let Some(screens) = self.screens.borrow().as_ref() {
            return screens.clone();
        }
        let desk = Rc::downgrade(self);
        let changed = move || {
            if let Some(desk) = desk.upgrade() {
                desk.publish("displays");
            }
        };
        let screens = displays::Screens::new(changed);
        self.screens.replace(Some(screens.clone()));
        screens
    }

    /// Answers a call once NetworkManager or BlueZ has done what it asks, or says why not.
    fn network(
        &self,
        request: &URISchemeRequest,
        change: impl Future<Output = Result<(), wifi::Trouble>> + 'static,
    ) {
        let request = request.clone();
        glib::spawn_future_local(async move {
            match change.await {
                Ok(()) => answer(&request, json!({})),
                Err(why) => refuse(&request, why.status, why.name, &why.message),
            }
        });
    }

    /// Stops listening to the sound, to Wi-Fi and to Bluetooth, once no page watches it.
    /// A page that watches again starts from a fresh reading.
    fn quiet(&self) {
        let watching = self.watching.borrow();
        if !watching.iter().any(|watch| watch.part.name == "sound") {
            self.hearing.take();
            self.heard.take();
        }
        if !watching.iter().any(|watch| watch.part.name == "wifi") {
            self.linking.take();
            self.linked.take();
        }
        if !watching.iter().any(|watch| watch.part.name == "bluetooth") {
            self.pairing.take();
            self.paired.take();
        }
    }

    /// Ends every watch the answers no longer allow, with the reason as its
    /// last line. A watch the person must be asked about again waits for
    /// their answer. Returns whether any is waiting.
    fn recheck(&self, manifest: &access::Manifest) -> bool {
        let mut stopped = Vec::new();
        self.watching.borrow_mut().retain_mut(|watch| {
            let Some(kind) = watch.part.access else {
                return true;
            };
            let verdict = access::verdict(&self.store, &self.id, manifest, kind);
            watch.paused = matches!(verdict, Verdict::Ask(_));
            let Verdict::Refuse(why) = verdict else {
                return true;
            };
            let line = json!({ "error": "NotAllowedError", "message": why });
            let _ = watch.out.write(format!("{line}\n").as_bytes());
            stopped.push(kind);
            false
        });
        self.quiet();
        // The person hears why the app has gone quiet, whatever the app does.
        for kind in stopped {
            self.warn(kind, manifest);
        }
        self.watching.borrow().iter().any(|watch| watch.paused)
    }

    /// Runs or refuses every held call the answers now decide, and asks the
    /// person about the first one they do not.
    pub fn settle(self: &Rc<Self>) {
        let manifest = access::manifest(&self.root);
        // The drawer's only handle lives in the bar. Release its strip
        // if that handle disappears while the drawer is open.
        if manifest.surface == Surface::Drawer
            && (!items::permitted(&self.store, self.apps(), &self.id)
                || self.store.state("bar", "bar.items") == State::Denied)
            && let Some(close) = self.closing.borrow().as_ref()
        {
            close();
        }
        let mut held = self.recheck(&manifest);
        self.publish("access.list");
        self.publish("drawer.unread");
        // An item shows in the bar from the moment the person allows it.
        if self.itemizing.borrow().is_some() {
            self.publish("bar.items");
            self.freshen();
        }
        for (kind, name, input, request) in self.waiting.take() {
            match access::verdict(&self.store, &self.id, &manifest, kind) {
                Verdict::Run => self.run(&name, &input, &request),
                Verdict::Refuse(why) => {
                    refuse(&request, 403, "NotAllowedError", &why);
                    self.warn(kind, &manifest);
                }
                Verdict::Ask(_) if self.backend.get().is_some() => {
                    refuse(
                        &request,
                        403,
                        "NotAllowedError",
                        "Approve this access in the app first.",
                    );
                    let words = access::wording(kind, &manifest).unwrap_or_else(|| kind.to_owned());
                    let text = format!(
                        "{} needs your answer before it can {words} in the background. Give it in System, under Access.",
                        manifest.name
                    );
                    self.say(&format!("unanswered {kind}"), &text, None);
                }
                Verdict::Ask(_) => {
                    held = true;
                    self.waiting.borrow_mut().push((kind, name, input, request));
                }
            }
        }
        // One card covers everything still unanswered, not one question each.
        let review = self.reviewing.get();
        // The drawer's existing button is already visible. Asking for
        // history alone need not also grant the page control of that button.
        let default_item = manifest.surface == Surface::Drawer
            && !review
            && !self
                .waiting
                .borrow()
                .iter()
                .any(|(kind, ..)| *kind == access::ITEM)
            && !self
                .watching
                .borrow()
                .iter()
                .any(|w| w.paused && w.part.access == Some(access::ITEM))
            && items::permitted(&self.store, self.apps(), &self.id);
        let lines: Vec<Line> = access::asked(&self.store, &self.id, &manifest)
            .into_iter()
            .filter(|(kind, _, state)| {
                (review || *state == State::Ask) && !(default_item && *kind == access::ITEM)
            })
            .map(|(kind, words, state)| Line {
                kind,
                words,
                on: state != State::Denied,
            })
            .collect();
        // A shipped popup such as Calendar may only declare the item the
        // bar already draws. Opening it needs no second prompt. A real
        // bar.set or bar.pressed call still waits for an explicit answer.
        let item_only = manifest.access == [access::ITEM]
            && items::permitted(&self.store, self.apps(), &self.id);
        let lines = match review || held || (self.wanted.get() && !item_only) {
            true => lines,
            false => Vec::new(),
        };
        if lines.is_empty() {
            // Nothing left to ask. Later questions wait for the app to need them.
            self.reviewing.set(false);
            self.wanted.set(false);
        }
        let asking: Vec<&'static str> = lines.iter().map(|line| line.kind).collect();
        if self.asking.replace(asking.clone()) != asking
            && let Some(show) = self.question.borrow().as_ref()
        {
            let card = Card {
                app: manifest.name.clone(),
                lines,
                review,
            };
            show((!asking.is_empty()).then_some(&card));
        }
    }

    /// A page is loading. Calls held for the last one are dropped, and the
    /// person is asked about anything this app lists that has no answer yet.
    pub fn begin(self: &Rc<Self>) {
        for (_, _, _, request) in self.waiting.take() {
            let message = "The page that asked has gone.";
            refuse(&request, 403, "NotAllowedError", message);
        }
        self.watching.take();
        self.events.take();
        self.screens.take();
        self.warned.take();
        // The Assistant answers questions with no access at all. It is
        // asked about when an agent first reaches for the desktop.
        self.wanted.set(!crate::assistant::trusted(&self.root));
        self.settle();
    }

    /// Lets go of everything held for a page that is gone for good: what
    /// it waited for and watched, its line to the internet, and whoever
    /// listened for its questions.
    pub fn end(&self) {
        self.events.take();
        for (_, _, _, request) in self.waiting.take() {
            refuse(
                &request,
                403,
                "NotAllowedError",
                "The page that asked has gone.",
            );
        }
        self.watching.take();
        if let Some(bridge) = self.bridge.take() {
            bridge.stop();
            bridge.close();
        }
        self.hearing.take();
        self.linking.take();
        self.pairing.take();
        // A scale or rate nobody kept goes back with the page that set it.
        self.screens.take();
        self.noting.take();
        if let Some(owner) = self.notification_bus.take() {
            gio::bus_unown_name(owner);
        }
        self.pacing.take();
        self.itemizing.take();
        self.clipping.take();
        self.question.take();
        self.warning.take();
        self.closing.take();
        self.holding.take();
        self.sizing.take();
        self.shaping.take();
    }

    /// Forgets what the person has been told, so it is said again if it
    /// still holds. For a page that was put away and will be shown again.
    pub fn forget(&self) {
        self.warned.take();
    }

    /// Records the person's answer to the card on screen: what they left
    /// switched on, or `None` if they allowed nothing. Returns whether the
    /// page should load again to start from the new answers.
    pub fn answer(self: &Rc<Self>, on: Option<&[&str]>) -> bool {
        let review = self.reviewing.replace(false);
        self.wanted.set(false);
        let asking = self.asking.borrow().clone();
        // Leaving a review changes nothing.
        let choices = asking
            .iter()
            .filter(|_| !(review && on.is_none()))
            .map(|kind| {
                let state = match on.is_some_and(|on| on.contains(kind)) {
                    true => State::Allowed,
                    false => State::Denied,
                };
                (*kind, state)
            });
        let failed = self.store.set_all(&self.id, choices).is_err();
        if failed {
            // Without a saved answer nothing is allowed.
            eprintln!("Could not save the person's answer.");
            for (_, _, _, request) in self.waiting.take() {
                let message = "The desktop could not save the person's answer.";
                refuse(&request, 403, "NotAllowedError", message);
            }
        }
        self.settle();
        review && on.is_some() && !failed
    }

    fn run(self: &Rc<Self>, name: &str, input: &Value, request: &URISchemeRequest) {
        if let Some(part) = name.strip_prefix(WATCH).and_then(part) {
            return self.open(part, request);
        }
        match name {
            "system.stats" => self.stats(request),
            "storage.get" | "storage.set" | "storage.remove" => {
                let Some(dir) = crate::appdata::folder(&self.id) else {
                    return refuse(request, 500, "NotReadableError", "No app storage folder.");
                };
                if self.storing.get() >= PATIENCE {
                    return refuse(
                        request,
                        429,
                        "QuotaExceededError",
                        "Too many storage requests in flight.",
                    );
                }
                self.storing.set(self.storing.get() + 1);
                let (desk, name, input, request) = (
                    self.clone(),
                    name.to_owned(),
                    input.clone(),
                    request.clone(),
                );
                glib::spawn_future_local(async move {
                    let result =
                        gio::spawn_blocking(move || crate::appdata::store(&dir, &name, &input))
                            .await;
                    desk.storing.set(desk.storing.get() - 1);
                    let request = &request;
                    if desk.store.state(&desk.id, access::STORAGE) != State::Allowed {
                        return refuse(
                            request,
                            403,
                            "NotAllowedError",
                            "Storage access was revoked.",
                        );
                    }
                    match result
                        .unwrap_or_else(|_| Err(std::io::Error::other("Storage task failed")))
                    {
                        Ok(value) => answer(request, value),
                        Err(e) if e.kind() == ErrorKind::InvalidInput => refuse(
                            request,
                            400,
                            "TypeError",
                            "Expected a valid key and a JSON value up to 60 KiB.",
                        ),
                        Err(e) if e.kind() == ErrorKind::StorageFull => refuse(
                            request,
                            413,
                            "QuotaExceededError",
                            "This app has reached its storage limit.",
                        ),
                        Err(_) => refuse(
                            request,
                            500,
                            "NotReadableError",
                            "App storage is unavailable.",
                        ),
                    }
                });
            }
            "events.emit" => match crate::appdata::emit(&self.id, input) {
                Ok(()) => answer(request, Value::Null),
                Err(_) => refuse(
                    request,
                    400,
                    "TypeError",
                    "Expected an event name and a JSON message up to 16 KiB.",
                ),
            },
            "desktop.describe" => {
                let describe = |part: &Part| {
                    json!({
                        "name": part.name,
                        "kind": if part.value { "value" } else { "call" },
                        "access": part.access,
                        "background": part.access.is_none_or(access::unseen),
                        "about": part.about.split_whitespace().collect::<Vec<_>>().join(" "),
                    })
                };
                answer(request, PARTS.iter().map(describe).collect());
            }
            "access.state" => {
                let Some(kind) = input["kind"].as_str() else {
                    return refuse(request, 400, "TypeError", "Expected a kind.");
                };
                let manifest = access::manifest(&self.root);
                let state = match access::verdict(&self.store, &self.id, &manifest, kind) {
                    Verdict::Run => State::Allowed,
                    Verdict::Ask(_) => State::Ask,
                    Verdict::Refuse(_) => State::Denied,
                };
                answer(request, json!({ "state": state.name() }));
            }
            "access.list" => {
                let apps = self.apps();
                answer(request, access::list(&self.store, apps));
            }
            "apps.list" => {
                let apps = self.apps();
                let mut all = access::apps(apps);
                let found = Rc::new(programs::installed());
                let files: Vec<PathBuf> =
                    found.iter().map(|program| program.file.clone()).collect();
                let chosen = packages::chosen(&files);
                let brief = |program: &programs::Program| {
                    let icon = programs::picture(&program.icon).is_some();
                    json!({ "app": program.id, "name": program.name, "surface": "tile",
                        "program": true, "about": program.about, "icon": icon,
                        "chosen": chosen.contains(&program.file) })
                };
                if let Some(all) = all.as_array_mut() {
                    all.extend(found.iter().map(brief));
                }
                // Kept for the pictures the page asks for next.
                self.programs.replace(Some(found));
                answer(request, all);
            }
            "bar.set" => {
                let text = input["text"].as_str().unwrap_or_default();
                let kept = items::dir().is_some_and(|dir| items::set(&dir, &self.id, text).is_ok());
                match kept {
                    true => answer(request, json!({})),
                    false => {
                        let message = "The desktop could not keep the text.";
                        refuse(request, 500, "NotReadableError", message);
                    }
                }
            }
            "bar.items" => match items::dir() {
                Some(dir) => {
                    self.trace();
                    let background = self.background.borrow();
                    answer(
                        request,
                        items::list(&self.store, self.apps(), &dir, &background),
                    );
                }
                None => answer(request, json!([])),
            },
            "programs.running" => {
                self.trace();
                self.look();
                answer(
                    request,
                    self.ran.borrow().clone().unwrap_or_else(|| json!([])),
                );
            }
            "programs.quit" => {
                // Only a start that runs now is ended, whatever name is given.
                let start = input["start"].as_str().unwrap_or_default();
                let runs = |start: &str| {
                    let all = running::starts(&running::slice());
                    all.iter().any(|each| each.unit == start)
                };
                match running::valid(start) && runs(start) {
                    true => match running::quit(start) {
                        Ok(()) => answer(request, json!({})),
                        Err(_) => {
                            let message = "The desktop could not close that program.";
                            refuse(request, 500, "OperationError", message);
                        }
                    },
                    false => {
                        let message = "No program is running under that name.";
                        refuse(request, 404, "NotFoundError", message);
                    }
                }
            }
            "clips" => match clips::dir() {
                Some(dir) => answer(request, clips::list(&dir, &format!("/desktop/{COPIED}"))),
                None => answer(request, json!([])),
            },
            "clips.forget" => {
                let gone = clips::dir()
                    .zip(input["id"].as_str())
                    .is_some_and(|(dir, id)| clips::forget(&dir, id));
                match gone {
                    true => answer(request, json!({})),
                    false => {
                        let message = "That is no longer among what you copied.";
                        refuse(request, 404, "NotFoundError", message)
                    }
                }
            }
            "clips.paste" => {
                let home = place::programs();
                let (Some(home), Some(dir)) = (home, clips::dir()) else {
                    let message = "The desktop is not installed.";
                    return refuse(request, 500, "OperationError", message);
                };
                let Some(id) = input["id"].as_str().map(str::to_owned) else {
                    return refuse(request, 400, "TypeError", "Expected an id.");
                };
                let (request, desk) = (request.clone(), self.clone());
                glib::spawn_future_local(async move {
                    let held = gio::spawn_blocking(move || clips::hold(&dir, &id, &home)).await;
                    match held {
                        Ok(Ok(())) => {
                            answer(&request, json!({}));
                            // The window goes, the one the person was in gets
                            // the keyboard back, and then it is sent paste.
                            if let Some(close) = desk.closing.borrow().as_ref() {
                                close();
                            }
                            let (asked, began) = (Cell::new(0), Instant::now());
                            glib::timeout_add_local(PASTE, move || {
                                let held =
                                    desk.holding.borrow().as_ref().is_some_and(|held| held());
                                if held && asked.replace(asked.get() + 1) < PASTES {
                                    return glib::ControlFlow::Continue;
                                }
                                let waited = began.elapsed().as_millis();
                                match hyprland::eval("clbr_edit(\"paste\")") {
                                    Ok(()) => eprintln!("clips: pasted {waited} ms after closing"),
                                    Err(why) => eprintln!("clips: not pasted: {why}"),
                                }
                                glib::ControlFlow::Break
                            });
                        }
                        Ok(Err(why)) => refuse(&request, 500, "OperationError", why),
                        Err(_) => {
                            let message = "It could not be put back on the clipboard.";
                            refuse(&request, 500, "OperationError", message)
                        }
                    }
                });
            }
            "awake" => answer(request, idle::value(&idle::now())),
            "awake.set" => {
                let next = match idle::change(&idle::now(), input) {
                    Ok(next) => next,
                    Err(why) => return refuse(request, 400, "TypeError", why),
                };
                let home = place::programs();
                let (Some(home), Some(state), Some(run)) = (home, idle::choice(), idle::run())
                else {
                    let message = "The desktop is not installed.";
                    return refuse(request, 500, "OperationError", message);
                };
                if idle::keep(&state, &run, &next).is_err() {
                    let message = "The desktop could not keep that.";
                    return refuse(request, 500, "OperationError", message);
                }
                self.publish("awake");
                // What watches for idle time is started again with the new times.
                let request = request.clone();
                glib::spawn_future_local(async move {
                    let started = gio::spawn_blocking(move || {
                        let start = std::process::Command::new(home.join(idle::START))
                            .env("CLBR_HOME", &home)
                            .status();
                        start.is_ok_and(|start| start.success())
                    });
                    match started.await {
                        Ok(true) => answer(&request, json!({})),
                        _ => {
                            let message = "That was kept, but the desktop could not start \
                                what watches for idle time.";
                            refuse(&request, 500, "OperationError", message);
                        }
                    }
                });
            }
            "power.do" => {
                let Some(way) = input["what"].as_str().and_then(power::way) else {
                    let message = "Expected what as \"lock\", \"sleep\", \"leave\", \"restart\" \
                        or \"off\".";
                    return refuse(request, 400, "TypeError", message);
                };
                let Some(home) = place::programs() else {
                    let message = "The desktop is not installed.";
                    return refuse(request, 500, "OperationError", message);
                };
                let request = request.clone();
                glib::spawn_future_local(async move {
                    let done = gio::spawn_blocking(move || power::act(way, &home)).await;
                    match done {
                        Ok(Ok(())) => answer(&request, json!({})),
                        Ok(Err(why)) => refuse(&request, 500, "OperationError", &why),
                        Err(_) => {
                            let message = "The desktop could not do that.";
                            refuse(&request, 500, "OperationError", message);
                        }
                    }
                });
            }
            "bar.open" | "bar.menu" => {
                let key = input["key"].as_str().unwrap_or_default();
                let at = input["at"].as_f64().unwrap_or(0.0).clamp(0.0, 20_000.0) as u32;
                // What stands in the bar is looked at afresh, so a press
                // is never taken for a program that has just gone.
                self.trace();
                let menu = name == "bar.menu";
                let press = {
                    let background = self.background.borrow();
                    items::press(&self.store, self.apps(), &background, key, menu)
                };
                let done = match press {
                    Some((app, items::Press::Drawer)) => self.start(&app, &[]),
                    Some((app, items::Press::Card(page, about))) => {
                        self.popup(&app, page, at, &about)
                    }
                    // The person pressed the program's own picture, and the
                    // desktop opens it. No page of the item's app is asked.
                    Some((_, items::Press::Program(program))) => Self::run_program(&program),
                    None => {
                        let message = "No item in the bar leads anywhere under that name.";
                        return refuse(request, 404, "NotFoundError", message);
                    }
                };
                match done {
                    Ok(()) => answer(request, json!({})),
                    Err(why) => refuse(request, 500, "NotReadableError", why),
                }
            }
            "apps.open" => match input["app"].as_str().map(|app| self.launch(app)) {
                Some(Ok(())) => answer(request, json!({})),
                Some(Err(why)) => refuse(request, 404, "NotFoundError", why),
                None => refuse(request, 400, "TypeError", "Expected an app."),
            },
            // Only the Websites app that came with the desktop reaches these:
            // one a person installed under that name, on a desktop that has
            // none of its own, is not it.
            "sites.list" | "sites.look" | "sites.add" | "sites.remove" | "sites.open"
                if !self.apps().ours(&self.id) =>
            {
                let message = "Only the desktop's own Websites app makes an app of a website.";
                refuse(request, 403, "NotAllowedError", message);
            }
            "sites.list" => answer(request, sites::list(self.apps())),
            "sites.look" => match input["address"].as_str().and_then(sites::typed) {
                Some(address) => self.look_up(address, request),
                None => {
                    let message = "That is not an address of the web. One looks like example.com.";
                    refuse(request, 400, "TypeError", message);
                }
            },
            "sites.add" => {
                let address = input["address"].as_str().and_then(sites::typed);
                let name = input["name"].as_str().and_then(sites::called);
                let (Some(address), Some(name)) = (address, name) else {
                    let message = "Expected the address of a website and a name for it.";
                    return refuse(request, 400, "TypeError", message);
                };
                // The picture and the hosts are what the desktop itself
                // found at this address. A page hands over neither.
                let looked = self.looked.borrow();
                let looked = looked.as_ref().filter(|looked| looked.address == address);
                let site = site::Site {
                    also: looked.map(|looked| looked.also.clone()).unwrap_or_default(),
                    address,
                };
                let icon = looked.and_then(|looked| looked.icon.as_deref());
                match sites::add(self.apps(), &name, &site, icon) {
                    Ok(app) => answer(request, json!({ "app": app })),
                    Err(why) => refuse(request, 409, "InvalidStateError", &why),
                }
            }
            "sites.remove" => {
                let app = input["app"].as_str().unwrap_or_default();
                match sites::remove(self.apps(), app) {
                    Ok(name) => answer(request, json!({ "name": name })),
                    Err(why) => refuse(request, 404, "NotFoundError", &why),
                }
            }
            "sites.open" => {
                let app = input["app"].as_str().unwrap_or_default();
                let opened = match sites::made(self.apps(), app) {
                    true => self.start(app, &[]),
                    false => Err("No website of yours is an app under that name."),
                };
                match opened {
                    Ok(()) => answer(request, json!({})),
                    Err(why) => refuse(request, 404, "NotFoundError", why),
                }
            }
            // The same for the Commands app that came with the desktop.
            "commands.list" | "commands.look" | "commands.add" | "commands.remove"
            | "commands.open"
                if !self.apps().ours(&self.id) =>
            {
                let message = "Only the desktop's own Commands app makes an app of a command.";
                refuse(request, 403, "NotAllowedError", message);
            }
            "commands.list" => answer(request, commands::list(self.apps())),
            "commands.look" => match input["command"].as_str().and_then(command::line) {
                Some(command) => Self::find_command(commands::look(&command), request),
                None => {
                    let message = "That is not a command. One is a line such as btop.";
                    refuse(request, 400, "TypeError", message);
                }
            },
            "commands.add" => {
                let command = input["command"].as_str().and_then(command::line);
                let name = input["name"].as_str().and_then(made::called);
                let (Some(command), Some(name)) = (command, name) else {
                    let message = "Expected a command and a name for it.";
                    return refuse(request, 400, "TypeError", message);
                };
                // The picture is what the desktop itself finds for the
                // command. A page hands over none.
                match commands::add(self.apps(), &name, &commands::look(&command)) {
                    Ok(app) => answer(request, json!({ "app": app })),
                    Err(why) => refuse(request, 409, "InvalidStateError", &why),
                }
            }
            "commands.remove" => {
                let app = input["app"].as_str().unwrap_or_default();
                match commands::remove(self.apps(), app) {
                    Ok(name) => answer(request, json!({ "name": name })),
                    Err(why) => refuse(request, 404, "NotFoundError", &why),
                }
            }
            "commands.open" => {
                let app = input["app"].as_str().unwrap_or_default();
                let opened = match commands::made(self.apps(), app) {
                    true => self.start(app, &[]),
                    false => Err("No command of yours is an app under that name."),
                };
                match opened {
                    Ok(()) => answer(request, json!({})),
                    Err(why) => refuse(request, 404, "NotFoundError", why),
                }
            }
            "files.opened" => match (files::handed(), files::trouble()) {
                (Some(file), _) if self.apps().ours(&self.id) => answer(request, file.said()),
                (None, Some(why)) => refuse(request, 404, "NotReadableError", &why),
                _ => answer(request, Value::Null),
            },
            "files.pick" => self.pick(None, request),
            "files.place" => match input["name"].as_str().and_then(files::named) {
                Some(name) => self.pick(Some(name), request),
                None => refuse(
                    request,
                    400,
                    "TypeError",
                    "Expected a name, with no folder.",
                ),
            },
            "launcher.show" => match self.start(LAUNCHER, &[]) {
                Ok(()) => answer(request, json!({})),
                Err(why) => refuse(request, 404, "NotFoundError", why),
            },
            "background.list" => match Self::backgrounds() {
                Some((found, choice, ours)) => {
                    let chosen = background::chosen(&found, &choice, &ours).map(|one| &one.id);
                    let listed = found.iter().map(|picture| {
                        json!({
                            "id": picture.id, "name": picture.name, "own": picture.own,
                            "chosen": chosen == Some(&picture.id),
                            "picture": format!("/desktop/{BEHIND}{}", picture.id),
                        })
                    });
                    answer(request, listed.collect());
                }
                None => {
                    let message = "The desktop could not find its pictures.";
                    refuse(request, 500, "NotReadableError", message);
                }
            },
            "background.set" => {
                // The page names one of the pictures listed. It never names a file.
                let id = input["id"].as_str().unwrap_or_default();
                let found = Self::backgrounds().and_then(|(found, choice, _)| {
                    let picture = found.into_iter().find(|picture| picture.id == id)?;
                    Some((picture, choice))
                });
                let Some((picture, choice)) = found else {
                    let message = "There is no picture of that name.";
                    return refuse(request, 404, "NotFoundError", message);
                };
                let shown = background::choose(&choice, &picture.file).and_then(|()| {
                    let home = place::programs().ok_or(std::io::ErrorKind::NotFound)?;
                    let show = std::process::Command::new(home.join(background::SHOW))
                        .env("CLBR_HOME", home)
                        .spawn();
                    // Collected off the main loop: it waits for the new picture to show.
                    show.map(|mut child| drop(std::thread::spawn(move || child.wait())))
                });
                match shown {
                    Ok(()) => answer(request, json!({})),
                    Err(_) => {
                        let message = "The desktop could not show that picture.";
                        refuse(request, 500, "OperationError", message);
                    }
                }
            }
            "background.colours" => {
                let id = input["id"].as_str().unwrap_or_default();
                let found = Self::backgrounds().and_then(|(found, ..)| {
                    let picture = found.into_iter().find(|picture| picture.id == id)?;
                    // The small copy is read where there is one: it is far quicker to open.
                    let small = background::kept()
                        .and_then(|kept| background::small(&kept, &picture.file))
                        .filter(|small| small.is_file());
                    Some(small.unwrap_or(picture.file))
                });
                let Some(file) = found else {
                    let message = "There is no picture of that name.";
                    return refuse(request, 404, "NotFoundError", message);
                };
                let request = request.clone();
                glib::spawn_future_local(async move {
                    let read = gio::spawn_blocking(move || {
                        let picture =
                            gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(&file, 160, -1, true)
                                .ok()?;
                        let (bytes, parts) =
                            (picture.read_pixel_bytes(), picture.n_channels() as usize);
                        let (across, row) =
                            (picture.width() as usize, picture.rowstride() as usize);
                        let rows = bytes.chunks(row).take(picture.height() as usize);
                        let pixels = rows.flat_map(|row| {
                            let row = &row[..(across * parts).min(row.len())];
                            row.chunks_exact(parts)
                                .map(|pixel| [pixel[0], pixel[1], pixel[2]])
                        });
                        Some(background::vivid(pixels))
                    });
                    match read.await.ok().flatten() {
                        Some(found) => {
                            let hex = |[red, green, blue]: [u8; 3]| {
                                json!(format!("#{red:02x}{green:02x}{blue:02x}"))
                            };
                            answer(&request, found.into_iter().map(hex).collect());
                        }
                        None => {
                            let message = "The desktop could not read that picture.";
                            refuse(&request, 500, "NotReadableError", message);
                        }
                    }
                });
            }
            "look.list" => {
                let (found, chosen) = look::all();
                let own = look::values(look::BASE);
                // A theme that is gone leaves the usual look, and that is the one marked.
                let now = match found.iter().any(|theme| theme.id == chosen.theme) {
                    true => chosen.theme.as_str(),
                    false => look::USUAL,
                };
                let themes = found.iter().map(|theme| {
                    let all = own.iter().chain(&theme.values);
                    let values: serde_json::Map<String, Value> = all
                        .map(|(name, value)| (name.clone(), json!(value)))
                        .collect();
                    json!({
                        "id": theme.id, "name": theme.name, "about": theme.about, "own": theme.own,
                        "chosen": theme.id == now, "values": values,
                    })
                });
                let accent = chosen
                    .accent
                    .map(|[red, green, blue]| format!("#{red:02x}{green:02x}{blue:02x}"));
                let themes: Vec<Value> = themes.collect();
                answer(
                    request,
                    json!({ "theme": now, "accent": accent, "themes": themes }),
                );
            }
            "look.set" => {
                let (found, mut chosen) = look::all();
                let wrong = |message| refuse(request, 400, "TypeError", message);
                match &input["theme"] {
                    Value::Null => {}
                    Value::String(id) if found.iter().any(|theme| theme.id == *id) => {
                        chosen.theme.clone_from(id);
                    }
                    _ => {
                        return refuse(
                            request,
                            404,
                            "NotFoundError",
                            "There is no theme of that name.",
                        );
                    }
                }
                match (input.get("accent"), input["accent"].as_str().map(look::hex)) {
                    (None, _) => {}
                    (Some(Value::Null), _) => chosen.accent = None,
                    (_, Some(Some(colour))) => chosen.accent = Some(colour),
                    _ => return wrong("Expected an accent as \"#rrggbb\", or null."),
                }
                if input.get("theme").is_none() && input.get("accent").is_none() {
                    return wrong("Expected a theme, an accent, or both.");
                }
                match look::choice().map(|state| look::keep(&state, &chosen)) {
                    Some(Ok(())) => {
                        dress();
                        answer(request, json!({}));
                    }
                    _ => {
                        let message = "The desktop could not keep that look.";
                        refuse(request, 500, "OperationError", message);
                    }
                }
            }
            "sound" => {
                let request = request.clone();
                glib::spawn_future_local(async move {
                    let level = gio::spawn_blocking(sound::now).await.ok().flatten();
                    answer(&request, level.unwrap_or(Value::Null));
                });
            }
            "sound.set" => {
                let Some(change) = sound::change(input) else {
                    let message = "Expected a volume from 0 to 1, muted as true or false, or both.";
                    return refuse(request, 400, "TypeError", message);
                };
                let request = request.clone();
                glib::spawn_future_local(async move {
                    let set = gio::spawn_blocking(move || sound::set(&change)).await;
                    match set {
                        Ok(true) => answer(&request, json!({})),
                        _ => {
                            let message = "There is no sound output to change.";
                            refuse(&request, 500, "NotReadableError", message);
                        }
                    }
                });
            }
            "displays" => match self.screens().value() {
                Some(screens) => answer(request, screens),
                None => {
                    let message = "The desktop could not read its monitors.";
                    refuse(request, 500, "NotReadableError", message);
                }
            },
            "displays.set" => {
                let Some(change) = displays::change(input) else {
                    let message = "Expected a monitor's name with a scale, rate, x and y or \
                        brightness, or a size of text.";
                    return refuse(request, 400, "TypeError", message);
                };
                match self.screens().set(&change) {
                    Ok(()) => answer(request, json!({})),
                    Err(why) => refuse(request, 409, "InvalidStateError", why),
                }
            }
            "displays.keep" => match input["keep"].as_bool() {
                Some(keep) => {
                    self.screens().settle(keep);
                    answer(request, json!({}));
                }
                None => refuse(request, 400, "TypeError", "Expected keep as true or false."),
            },
            "bluetooth" => {
                let request = request.clone();
                glib::spawn_future_local(async move {
                    answer(&request, bluetooth::now().await.unwrap_or(Value::Null));
                });
            }
            "bluetooth.search" => self.network(request, bluetooth::search()),
            "bluetooth.set" => match input["on"].as_bool() {
                Some(on) => self.network(request, bluetooth::set(on)),
                None => refuse(request, 400, "TypeError", "Expected on as true or false."),
            },
            "bluetooth.answer" => match input["yes"].as_bool() {
                Some(yes) => self.network(request, bluetooth::answer(yes)),
                None => refuse(request, 400, "TypeError", "Expected yes as true or false."),
            },
            "bluetooth.connect" | "bluetooth.disconnect" | "bluetooth.forget" => {
                let Some(id) = input["id"].as_str().map(str::to_owned) else {
                    let message = "Expected the id of a device, as the watched devices give it.";
                    return refuse(request, 400, "TypeError", message);
                };
                match name {
                    "bluetooth.disconnect" => {
                        self.network(request, async move { bluetooth::disconnect(&id).await })
                    }
                    "bluetooth.forget" => {
                        self.network(request, async move { bluetooth::forget(&id).await })
                    }
                    _ if self.connecting.replace(true) => {
                        let message = "A device is already being connected.";
                        refuse(request, 409, "InvalidStateError", message);
                    }
                    _ => {
                        let desk = Rc::downgrade(self);
                        self.network(request, async move {
                            let connected = bluetooth::connect(&id).await;
                            if let Some(desk) = desk.upgrade() {
                                desk.connecting.set(false);
                            }
                            connected
                        });
                    }
                }
            }
            "keys" => match keys::now(|id| self.called(id)) {
                Ok(all) => answer(request, all),
                Err(why) => refuse(request, why.status, why.name, &why.message),
            },
            "keys.name" => match keys::pressed(input)
                .map(|pressed| keys::name(&pressed, |id| self.called(id)))
            {
                Ok(Ok(named)) => answer(request, named),
                Ok(Err(why)) => refuse(request, why.status, why.name, &why.message),
                Err(why) => refuse(request, 400, "TypeError", why),
            },
            "keys.add" => {
                let pressed = match keys::pressed(input) {
                    Ok(pressed) => pressed,
                    Err(why) => return refuse(request, 400, "TypeError", why),
                };
                let app = input["app"].as_str().filter(|app| keys::opens(app));
                let Some(app) = app.filter(|app| self.called(app).is_some()) else {
                    let message = "No app or program is installed under that name.";
                    return refuse(request, 404, "NotFoundError", message);
                };
                match keys::add(&pressed, app, |id| self.called(id)) {
                    Ok(()) => {
                        self.publish("keys");
                        answer(request, json!({}));
                    }
                    Err(why) => refuse(request, why.status, why.name, &why.message),
                }
            }
            "keys.set" => {
                let set = match (input["keys"].as_str(), keys::pressed(input)) {
                    (Some(read), Ok(to)) => keys::set(read, &to, |id| self.called(id)),
                    (None, _) => Err(keys::unread()),
                    (_, Err(why)) => Err(keys::unusable(why)),
                };
                match set {
                    Ok(()) => {
                        self.publish("keys");
                        answer(request, json!({}));
                    }
                    Err(why) => refuse(request, why.status, why.name, &why.message),
                }
            }
            "keys.reset" => {
                let reset = match input["keys"].as_str() {
                    Some(read) => keys::reset(read, |id| self.called(id)),
                    None => Err(keys::unread()),
                };
                match reset {
                    Ok(()) => {
                        self.publish("keys");
                        answer(request, json!({}));
                    }
                    Err(why) => refuse(request, why.status, why.name, &why.message),
                }
            }
            "keys.listen" => match keys::listen(input["on"].as_bool().unwrap_or(true)) {
                Ok(()) => answer(request, json!({})),
                Err(why) => refuse(request, why.status, why.name, &why.message),
            },
            "keys.remove" => match input["keys"].as_str().map(keys::remove) {
                Some(Ok(())) => {
                    self.publish("keys");
                    answer(request, json!({}));
                }
                Some(Err(why)) => refuse(request, why.status, why.name, &why.message),
                None => refuse(
                    request,
                    400,
                    "TypeError",
                    "Expected the keys of a shortcut.",
                ),
            },
            "wifi" => {
                let request = request.clone();
                glib::spawn_future_local(async move {
                    answer(&request, wifi::now().await.unwrap_or(Value::Null));
                });
            }
            "wifi.scan" => self.network(request, wifi::scan()),
            "wifi.leave" => self.network(request, wifi::leave()),
            "wifi.set" => match input["on"].as_bool() {
                Some(on) => self.network(request, wifi::set(on)),
                None => refuse(request, 400, "TypeError", "Expected on as true or false."),
            },
            "wifi.forget" => match input["name"].as_str().map(str::to_owned) {
                Some(name) => self.network(request, async move { wifi::forget(&name).await }),
                None => refuse(request, 400, "TypeError", "Expected the name of a network."),
            },
            "wifi.join" => {
                let Some(wish) = wifi::wish(input) else {
                    let message = "Expected the name of a network, and a password if it has one.";
                    return refuse(request, 400, "TypeError", message);
                };
                if self.joining.replace(true) {
                    let message = "A network is already being joined.";
                    return refuse(request, 409, "InvalidStateError", message);
                }
                let desk = Rc::downgrade(self);
                self.network(request, async move {
                    let joined = wifi::join(&wish).await;
                    if let Some(desk) = desk.upgrade() {
                        desk.joining.set(false);
                    }
                    joined
                });
            }
            "workspaces" => match hyprland::workspaces() {
                Some(places) => answer(request, places),
                None => {
                    let message = "The desktop has no workspaces to list.";
                    refuse(request, 500, "NotReadableError", message);
                }
            },
            "workspaces.show" => {
                let id = input["id"].as_u64().filter(|id| (1..=10).contains(id));
                match id.map(|id| hyprland::show(id as u8)) {
                    Some(Ok(())) => answer(request, json!({})),
                    Some(Err(_)) => {
                        let message = "The desktop could not show that workspace.";
                        refuse(request, 500, "NotReadableError", message);
                    }
                    None => refuse(request, 400, "TypeError", "Expected an id from 1 to 10."),
                }
            }
            "notifications.send" => {
                let text = |part: &str| input[part].as_str().unwrap_or_default();
                let sent = notes::dir()
                    .ok_or(ErrorKind::NotFound.into())
                    .and_then(|dir| {
                        notes::post(
                            &dir,
                            Some(&self.id),
                            &self.name(),
                            text("title"),
                            text("body"),
                        )
                    });
                match sent {
                    Ok(id) => answer(request, json!({ "id": id })),
                    Err(err) if err.kind() == ErrorKind::InvalidInput => {
                        refuse(request, 400, "TypeError", "Expected a title.")
                    }
                    Err(_) => {
                        let message = "The desktop could not keep the notification.";
                        refuse(request, 500, "NotReadableError", message);
                    }
                }
            }
            "notifications" | "notifications.history" | "drawer.unread" => {
                answer(request, self.value(name).unwrap_or_else(|| json!([])));
            }
            "notifications.expire" | "notifications.update" => {
                let (action, ids) = if name == "notifications.expire" {
                    (
                        notes::Change::Expire,
                        input["id"].as_str().map(|id| vec![id]),
                    )
                } else {
                    let action = match input["action"].as_str() {
                        Some("read") => notes::Change::Read,
                        Some("unread") => notes::Change::Unread,
                        Some("clear") => notes::Change::Clear,
                        _ => {
                            return refuse(
                                request,
                                400,
                                "TypeError",
                                "Expected read, unread or clear.",
                            );
                        }
                    };
                    let ids = input["ids"]
                        .as_array()
                        .and_then(|ids| ids.iter().map(Value::as_str).collect());
                    (action, ids)
                };
                let Some(ids) = ids else {
                    return refuse(request, 400, "TypeError", "Expected notification ids.");
                };
                let result = notes::dir()
                    .ok_or(std::io::ErrorKind::NotFound.into())
                    .and_then(|dir| notes::change(&dir, &ids, action));
                match result {
                    Ok(()) => answer(request, json!({})),
                    Err(e) if e.kind() == std::io::ErrorKind::InvalidInput => {
                        refuse(request, 400, "TypeError", "Invalid notification ids.")
                    }
                    Err(_) => refuse(
                        request,
                        500,
                        "NotReadableError",
                        "Could not update notifications.",
                    ),
                }
            }
            "notifications.dismiss" => {
                let gone = notes::dir()
                    .zip(input["id"].as_str())
                    .is_some_and(|(dir, id)| notes::dismiss(&dir, id));
                match gone {
                    true => answer(request, json!({})),
                    false => refuse(
                        request,
                        404,
                        "NotFoundError",
                        "No notification has that id.",
                    ),
                }
            }
            "packages.lookup" => {
                let names = input["names"]
                    .as_array()
                    .filter(|names| names.len() <= RESULTS)
                    .and_then(|names| {
                        names
                            .iter()
                            .map(|name| {
                                name.as_str()
                                    .filter(|name| packages::named(name))
                                    .map(str::to_owned)
                            })
                            .collect::<Option<Vec<_>>>()
                    });
                let Some(names) = names else {
                    return refuse(
                        request,
                        400,
                        "TypeError",
                        "Expected at most 40 package names.",
                    );
                };
                let request = request.clone();
                self.software(move |catalog| match catalog {
                    Some(catalog) => answer(&request, catalog.lookup(&names)),
                    None => refuse(&request, 500, "NotReadableError", UNREAD),
                });
            }
            "packages.search" | "packages.installed" => {
                let query = input["query"].as_str().map(str::to_owned);
                let (query, request) = match (name, query) {
                    ("packages.search", None) => {
                        return refuse(request, 400, "TypeError", "Expected a query.");
                    }
                    ("packages.search", query) => (query, request.clone()),
                    _ => (None, request.clone()),
                };
                self.software(move |catalog| match (catalog, query) {
                    (Some(catalog), Some(query)) => {
                        let query: String = query.chars().take(100).collect();
                        answer(&request, catalog.search(&query, RESULTS))
                    }
                    (Some(catalog), None) => answer(&request, catalog.installed()),
                    (None, _) => refuse(&request, 500, "NotReadableError", UNREAD),
                });
            }
            "packages.info" => match input["package"].as_str() {
                Some(package) if packages::named(package) => {
                    self.package(package.to_owned(), request);
                }
                _ => refuse(request, 400, "TypeError", "Expected a package."),
            },
            "packages.community" => match input["query"].as_str() {
                Some(query) => {
                    let query: String = query.chars().take(100).collect();
                    Self::community(&query, request);
                }
                None => refuse(request, 400, "TypeError", "Expected a query."),
            },
            "packages.install" | "packages.remove" | "packages.build" => {
                match input["package"].as_str() {
                    Some(package) if packages::named(package) => {
                        let method = match name {
                            "packages.install" => "Install",
                            "packages.build" => "Build",
                            _ => "Remove",
                        };
                        Self::change(method, package, request);
                    }
                    _ => refuse(request, 400, "TypeError", "Expected a package."),
                }
            }
            "window.unsaved" => {
                self.unsaved.set(input["unsaved"] == true);
                // Any word from the page means it may be asked again.
                self.told_leaving.set(false);
                answer(request, json!({}));
            }
            "window.close" => {
                answer(request, json!({}));
                if let Some(close) = self.closing.borrow().as_ref() {
                    close();
                }
            }
            "access.set" => match access::withdraw(&self.store, input) {
                Ok(()) => answer(request, json!({})),
                Err(Refusal::Forbidden(why)) => refuse(request, 403, "NotAllowedError", why),
                Err(Refusal::Malformed(why)) => refuse(request, 400, "TypeError", why),
            },
            _ => refuse(request, 404, "NotFoundError", "No such call."),
        }
    }

    fn stats(self: &Rc<Self>, request: &URISchemeRequest) {
        let ticks = || read("/proc/stat").as_deref().and_then(system::ticks);
        let Some(now) = ticks() else {
            return refuse(
                request,
                500,
                "NotReadableError",
                "This computer gave no reading.",
            );
        };
        let reply = |request: &URISchemeRequest, load: f64| answer(request, stats(load));
        if let Some((before, last)) = self.reading.get() {
            // Two calls in the same instant share the earlier figure.
            let load = system::load(before, now).unwrap_or(last);
            self.reading.set(Some((now, load)));
            return reply(request, load);
        }
        // Load needs two readings. A first call takes them a moment apart.
        let (desk, request) = (self.clone(), request.clone());
        glib::timeout_add_local_once(Duration::from_millis(200), move || {
            let after = ticks().unwrap_or(now);
            let load = system::load(now, after).unwrap_or(0.0);
            desk.reading.set(Some((after, load)));
            reply(&request, load);
        });
    }
}

/// A reading of the computer, given the processor load.
fn stats(load: f64) -> Value {
    let threads = read("/proc/stat").map_or(0, |stat| system::threads(&stat));
    let memory = read("/proc/meminfo").as_deref().and_then(system::memory);
    let (total, available) = memory.unwrap_or_default();
    json!({
        "cpu": { "threads": threads, "load": load },
        "memory": { "total": total, "available": available },
    })
}

/// What a web view knows about the app it shows.
struct Bound {
    desk: Rc<Desk>,
    home: PathBuf,
    origin: String,
    /// What its kind of window adds to the desktop's look.
    look: String,
    policy: String,
}

/// A web view for an app not yet chosen. It answers nothing until it is
/// bound to one, and can be bound once.
pub struct Blank {
    view: WebView,
    session: NetworkSession,
    content: UserContentManager,
    bound: Rc<OnceCell<Bound>>,
}

/// Answers with one of the app's own files. Its page is held to the app's
/// policy by this answer too, whatever view loaded it.
pub(crate) fn file(request: &URISchemeRequest, kind: &str, policy: &str, body: Vec<u8>) {
    let length = body.len() as i64;
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(body));
    let response = URISchemeResponse::new(&stream, length);
    response.set_status(200, None);
    response.set_content_type(kind);
    held(&response, policy);
    request.finish_with_response(&response);
}

/// Builds a view with no app bound to it yet. With a `policy`, the engine
/// holds every page in the view to it, and to nothing a page brings.
fn blank(policy: Option<&str>) -> Blank {
    let context = WebContext::new();
    let security = context.security_manager().unwrap();
    security.register_uri_scheme_as_secure(SCHEME);
    security.register_uri_scheme_as_cors_enabled(SCHEME);
    let bound: Rc<OnceCell<Bound>> = Rc::default();
    context.register_uri_scheme(SCHEME, {
        let bound = bound.clone();
        move |request| {
            let Some(bound) = bound.get() else {
                let none = gio::IOErrorEnum::NotFound;
                return request.finish_error(&mut glib::Error::new(none, "No app yet"));
            };
            let path = request
                .uri()
                .filter(|uri| uri.starts_with(&bound.origin))
                .and_then(|_| request.path());
            // The desktop's own paths come first, so an app's files cannot stand in for them.
            match path.as_deref() {
                Some("/desktop/backend.html") if bound.desk.backend.get().is_some() => {
                    let script = bound.desk.backend.get().unwrap();
                    let html = format!(r#"<!doctype html><meta charset="utf-8"><script type="module" src="/{script}"></script>"#);
                    return file(request,"text/html",&bound.policy,html.into_bytes());
                }
                Some("/desktop.js") => {
                    return send(request, 200, "text/javascript", MODULE.into());
                }
                Some("/lit.js") => {
                    return send(request, 200, "text/javascript", LIT.into());
                }
                Some("/kit.js") => {
                    return send(request, 200, "text/javascript", KIT.into());
                }
                // One of the desktop's icons, for any app, by its name.
                Some(path) if path.starts_with("/icons/") => {
                    let name = path["/icons/".len()..].strip_suffix(".svg");
                    return match name.and_then(icons::picture) {
                        Some(picture) => send(request, 200, "image/svg+xml", picture.into()),
                        None => {
                            let message = "The desktop has no icon of that name.";
                            refuse(request, 404, "NotFoundError", message)
                        }
                    };
                }
                // The desktop's own values, then the person's theme and accent, then what
                // this kind of window adds. A later one wins over an earlier one.
                Some(path) if path == "/desktop.css" || path.starts_with("/desktop.css?") => {
                    let all = format!("{}\n{}\n{}\n", look::BASE, dressed(), bound.look);
                    return send(request, 200, "text/css", all.into());
                }
                Some("/colibrium.png") => {
                    let logo = include_bytes!("../apps/bar/logo.png");
                    return send(request, 200, "image/png", logo.as_slice().into());
                }
                Some("/geist.woff2") => return send(request, 200, "font/woff2", TYPE.into()),
                Some("/geist-mono.woff2") => {
                    return send(request, 200, "font/woff2", FIGURES.into());
                }
                Some(path) if path.starts_with("/desktop/") => {
                    return bound.desk.call(&path["/desktop/".len()..], request);
                }
                _ => {}
            }
            let found = path.and_then(|path| resolve(&bound.home, &path));
            match found.as_ref().map(std::fs::read) {
                Some(Ok(data)) => {
                    let kind = found.as_deref().map_or("", content_type);
                    file(request, kind, &bound.policy, data);
                }
                _ => request.finish_error(&mut glib::Error::new(
                    gio::IOErrorEnum::NotFound,
                    "Not part of this app",
                )),
            }
        }
    });
    let session = NetworkSession::new_ephemeral();
    let content = UserContentManager::new();
    content.register_script_message_handler("blocked", Some(WORLD));
    content.add_script(&UserScript::for_world(
        REPORT,
        UserContentInjectedFrames::AllFrames,
        UserScriptInjectionTime::Start,
        WORLD,
        &[],
        &[],
    ));
    content.connect_script_message_received(Some("blocked"), {
        let bound = bound.clone();
        move |_, address| {
            if let Some(bound) = bound.get() {
                bound.desk.blocked(&address.to_str());
            }
        }
    });
    if std::env::var_os(CONSOLE).is_some() {
        content.register_script_message_handler("said", None);
        content.add_script(&UserScript::new(
            SAID,
            UserContentInjectedFrames::TopFrame,
            UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        content.connect_script_message_received(Some("said"), |_, said| {
            let said = said.to_str();
            let most = (0..=SAID_MOST.min(said.len())).rfind(|&at| said.is_char_boundary(at));
            eprintln!("page {}", &said[..most.unwrap_or(0)]);
        });
    }
    let view = WebView::builder()
        .web_context(&context)
        .network_session(&session)
        .user_content_manager(&content)
        .settings(&surface::settings());
    let view = match policy {
        Some(policy) => view.default_content_security_policy(policy),
        None => view,
    }
    .build();
    surface::guard(&view, {
        let bound = bound.clone();
        // Until an app is bound, only the empty page loads.
        move |uri| match bound.get() {
            Some(bound) if bound.desk.backend.get().is_some() => {
                uri == format!("{}desktop/backend.html", bound.origin)
            }
            Some(bound) => uri.starts_with(&bound.origin),
            None => uri == EMPTY,
        }
    });
    Blank {
        view,
        session,
        content,
        bound,
    }
}

impl Blank {
    /// A view started ahead of time. Its page process is running before
    /// anyone asks for a page, which is most of what opening one costs.
    /// The view cannot name an app's sites yet, and a policy of its own
    /// would replace the one a page arrives with. So it has none, and each
    /// page is held to its app's policy by the answer that delivers it.
    pub fn spare() -> Blank {
        let ahead = blank(None);
        ahead.view.load_uri(EMPTY);
        ahead
    }

    /// The view, to put in a window before it has an app.
    pub fn view(&self) -> &WebView {
        &self.view
    }

    /// Gives the view to one app, for good.
    pub fn bind(self, desk: &Rc<Desk>) -> WebView {
        let corner = matches!(desk.surface(), Surface::Corner(..) | Surface::Sign(..));
        let tile = matches!(desk.surface(), Surface::Tile);
        // A popup of any app looks and is measured as a popup.
        let popup = desk.shaping.borrow().is_some();
        let corner = corner && !popup;
        let look = match (corner, desk.glass()) {
            _ if popup => hung(),
            (true, _) => HELD.to_owned(),
            (false, true) if tile => GLASS_TILE.to_owned(),
            (false, true) => SEE_THROUGH.to_owned(),
            (false, false) => String::new(),
        };
        // An app that lists sites reaches them through the desktop, and only them.
        let sites = access::manifest(&desk.root).sites;
        if let Some(proxy) = Some(&sites)
            .filter(|sites| !sites.is_empty())
            .and_then(|_| desk.listen())
        {
            let settings = NetworkProxySettings::new(Some(&proxy), &[]);
            self.session
                .set_proxy_settings(NetworkProxyMode::Custom, Some(&settings));
        }
        if corner {
            self.content
                .register_script_message_handler("height", Some(WORLD));
            self.content.add_script(&UserScript::for_world(
                MEASURE,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                WORLD,
                &[],
                &[],
            ));
            self.content
                .connect_script_message_received(Some("height"), {
                    let desk = desk.clone();
                    move |_, height| {
                        if let Some(fit) = desk.sizing.borrow().as_ref() {
                            fit(height.to_int32());
                        }
                    }
                });
        }
        if popup {
            self.content
                .register_script_message_handler("card", Some(WORLD));
            self.content.add_script(&UserScript::for_world(
                TRACE,
                UserContentInjectedFrames::TopFrame,
                UserScriptInjectionTime::Start,
                WORLD,
                &[],
                &[],
            ));
            self.content.connect_script_message_received(Some("card"), {
                let desk = desk.clone();
                move |_, shares| {
                    let shares = shares.to_str();
                    let mut parts = shares.split(' ').map(str::parse::<f64>);
                    let mut next = || parts.next().and_then(Result::ok);
                    let (Some(left), Some(top), Some(across), Some(down)) =
                        (next(), next(), next(), next())
                    else {
                        return;
                    };
                    if let Some(reach) = desk.shaping.borrow().as_ref() {
                        reach([left, top, across, down]);
                    }
                }
            });
        }
        let bound = Bound {
            desk: desk.clone(),
            home: desk.root.clone(),
            origin: address(&desk.id),
            look,
            policy: policy_of(desk),
        };
        if self.bound.set(bound).is_err() {
            unreachable!("a view is bound once");
        }
        if desk.backend.get().is_none() {
            follow_look(&self.view);
        }
        // A page that asks for the whole screen gets it only in a tile of
        // an app that came with the desktop. Any other fills its own
        // window, and the person is told how to give it the screen.
        if !(tile && desk.apps().ours(&desk.id)) {
            let desk = desk.clone();
            self.view.connect_enter_fullscreen(move |_| {
                desk.say("screen", &kept_in(&desk.name()), None);
                true
            });
        }
        self.view
    }
}

/// What the person is told when a page asked for the whole screen and
/// was kept in its window.
fn kept_in(name: &str) -> String {
    format!(
        "{name} asked for the whole screen and was kept in its window. \
         Press Super + F to give it the screen yourself."
    )
}

/// A web view for one app, built when it is asked for.
pub fn view(desk: &Rc<Desk>) -> WebView {
    blank(Some(&policy_of(desk))).bind(desk)
}

pub(crate) fn backend_view(desk: &Rc<Desk>, script: &str) -> WebView {
    desk.backend
        .set(script.to_owned())
        .expect("one entry per backend");
    view(desk)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("apps/system")
            .canonicalize()
            .unwrap()
    }

    #[test]
    fn styles_made_by_a_script_are_the_only_thing_the_word_loosens() {
        assert_eq!(policy(&[], false), POLICY);
        let loose = policy(&[], true);
        assert!(loose.contains("; style-src 'self' 'unsafe-inline'; "));
        assert!(loose.contains("; script-src 'self'; "));
        assert_eq!(loose.matches("unsafe").count(), 1);
        assert_eq!(loose.replace(" 'unsafe-inline'", ""), POLICY);
    }

    #[test]
    fn serves_only_files_inside_the_app() {
        let root = system();
        assert_eq!(resolve(&root, "/"), Some(root.join("index.html")));
        assert_eq!(resolve(&root, "/app.js"), Some(root.join("app.js")));
        for outside in [
            "/../../Cargo.toml",
            "/../system/../../Cargo.toml",
            "//etc/hostname",
            "/missing.js",
            "/.",
        ] {
            assert_eq!(resolve(&root, outside), None, "{outside}");
        }
    }

    #[test]
    fn follows_no_link_out_of_the_app() {
        let dir = std::env::temp_dir().join(format!("clbr-app-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", dir.join("leak.txt")).unwrap();
        let root = dir.canonicalize().unwrap();
        let found = resolve(&root, "/leak.txt");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, None);
    }

    #[test]
    fn a_script_with_no_window_reaches_only_a_few_things() {
        // Named one by one, so a new call is let through on purpose.
        let open: Vec<&str> = PARTS
            .iter()
            .filter(|part| part.access.is_some_and(access::unseen))
            .map(|part| part.name)
            .collect();
        assert_eq!(
            open,
            [
                "storage.get",
                "storage.set",
                "storage.remove",
                "events.emit",
                "events",
                "system.stats",
                "notifications.send",
                "bar.set",
                "bar.pressed",
            ]
        );
        for part in &PARTS {
            let kept = part.access.filter(|kind| !access::unseen(kind));
            assert_eq!(kept_from_unseen(part.name), kept, "{}", part.name);
            let watched = format!("{WATCH}{}", part.name);
            assert_eq!(kept_from_unseen(&watched), kept, "{watched}");
        }
        // What acts for the person, or reads what they do, waits for a window.
        assert_eq!(kept_from_unseen("power.do"), Some("power"));
        assert_eq!(kept_from_unseen("apps.open"), Some("apps.open"));
        assert_eq!(kept_from_unseen("clips.paste"), Some(access::CLIPBOARD));
        assert_eq!(kept_from_unseen("watch/clips"), Some(access::CLIPBOARD));
        assert_eq!(
            kept_from_unseen("watch/notifications"),
            Some("notifications")
        );
        assert_eq!(kept_from_unseen("access.set"), Some(access::MANAGE));
        // So do the pictures the desktop serves.
        assert_eq!(kept_from_unseen("clip/1"), Some(access::CLIPBOARD));
        assert_eq!(kept_from_unseen("icon/firefox"), Some(access::SOFTWARE));
        assert_eq!(kept_from_unseen("apps/icon/steam"), Some(access::RUNNING));
        assert_eq!(kept_from_unseen("background/1"), Some(access::BACKGROUND));
        // What needs no access is open, and a name the desktop does not
        // know is answered as one.
        assert_eq!(kept_from_unseen("access.state"), None);
        assert_eq!(kept_from_unseen("desktop.describe"), None);
        assert_eq!(kept_from_unseen("made.up"), None);
    }

    #[test]
    fn every_call_that_reaches_the_computer_needs_access() {
        assert_eq!(needs("system.stats"), Some(Some("system.stats")));
        for call in ["access.list", "access.set"] {
            assert_eq!(needs(call), Some(Some(access::MANAGE)));
        }
        for call in ["list", "look", "add", "remove", "open"] {
            let call = format!("sites.{call}");
            assert_eq!(needs(&call), Some(Some(access::SITES)), "{call}");
            // A script with no window makes no app of a website.
            assert_eq!(kept_from_unseen(&call), Some(access::SITES), "{call}");
            // Nor one of a command.
            let call = call.replace("sites.", "commands.");
            assert_eq!(needs(&call), Some(Some(access::COMMANDS)), "{call}");
            assert_eq!(kept_from_unseen(&call), Some(access::COMMANDS), "{call}");
        }
        assert_eq!(needs("apps.list"), Some(Some("apps.list")));
        assert_eq!(needs("apps.open"), Some(Some("apps.open")));
        // Seeing what runs is one thing to allow. Closing it is another.
        assert_eq!(needs("programs.running"), Some(Some("programs.running")));
        assert_eq!(needs("programs.quit"), Some(Some("programs.quit")));
        // Showing the launcher is asked for by itself, and is not a way to open any app.
        assert_eq!(needs("launcher.show"), Some(Some("launcher")));
        // Ending the session or the computer's run is asked for by itself.
        assert_eq!(needs("power.do"), Some(Some("power")));
        // Keeping the computer awake is another thing to allow than switching it off.
        assert_eq!(needs("awake"), Some(Some("awake")));
        assert_eq!(needs("awake.set"), Some(Some("awake")));
        // Seeing what was copied, pasting it again and forgetting it are one thing to allow.
        for call in ["clips", "clips.paste", "clips.forget"] {
            assert_eq!(needs(call), Some(Some("clipboard")));
        }
        assert_eq!(needs("packages.lookup"), Some(Some(access::SOFTWARE)));
        assert_eq!(needs("packages.progress"), Some(Some("packages.change")));
        // An app sets its own item. Only the bar sees every item and opens what they lead to.
        for call in ["bar.set", "bar.pressed"] {
            assert_eq!(needs(call), Some(Some(access::ITEM)));
        }
        for call in ["bar.items", "bar.open", "bar.menu"] {
            assert_eq!(needs(call), Some(Some("bar.items")));
        }
        // Sending is one thing to allow. Reading what every app sent is another.
        assert_eq!(
            needs("notifications.send"),
            Some(Some("notifications.send"))
        );
        for call in ["notifications.history", "notifications.update"] {
            assert_eq!(needs(call), Some(Some("notifications.history")));
        }
        for call in [
            "notifications",
            "notifications.dismiss",
            "notifications.expire",
        ] {
            assert_eq!(needs(call), Some(Some("notifications")));
        }
        // Hearing how loud it is is one thing to allow. Changing it is another.
        assert_eq!(needs("sound"), Some(Some("sound")));
        assert_eq!(needs("sound.set"), Some(Some("sound.change")));
        // Seeing the shortcuts is one thing to allow. Changing them is another.
        for call in ["keys", "keys.name"] {
            assert_eq!(needs(call), Some(Some("keys")));
        }
        for call in [
            "keys.add",
            "keys.remove",
            "keys.listen",
            "keys.set",
            "keys.reset",
        ] {
            assert_eq!(needs(call), Some(Some("keys.change")));
        }
        // The same for Bluetooth: seeing the devices, and connecting one.
        for call in ["bluetooth", "bluetooth.search"] {
            assert_eq!(needs(call), Some(Some("bluetooth")));
        }
        for call in ["set", "connect", "answer", "disconnect", "forget"] {
            let call = format!("bluetooth.{call}");
            assert_eq!(needs(&call), Some(Some("bluetooth.change")));
        }
        // Seeing the networks nearby is one thing to allow. Joining one is another.
        for call in ["wifi", "wifi.scan"] {
            assert_eq!(needs(call), Some(Some("wifi")));
        }
        for call in ["wifi.set", "wifi.join", "wifi.leave", "wifi.forget"] {
            assert_eq!(needs(call), Some(Some("wifi.change")));
        }
        assert_eq!(needs("displays"), Some(Some("displays")));
        for call in ["displays.set", "displays.keep"] {
            assert_eq!(needs(call), Some(Some("displays.change")));
        }
        // Seeing the pictures and their colours is one thing to allow. Putting one behind everything is another.
        for call in ["background.list", "background.colours"] {
            assert_eq!(needs(call), Some(Some("background")));
        }
        assert_eq!(needs("background.set"), Some(Some("background.change")));
        // The same for the look: seeing the themes, and changing the theme or the accent.
        assert_eq!(needs("look.list"), Some(Some("look")));
        assert_eq!(needs("look.set"), Some(Some("look.change")));
        // Asking about its own standing tells an app nothing about the computer.
        assert_eq!(needs("access.state"), Some(None));
        assert_eq!(needs("system.shutdown"), None);
    }

    #[test]
    fn everything_an_app_can_reach_is_described() {
        for part in &PARTS {
            assert!(!part.about.is_empty(), "{}", part.name);
            // What needs access is something the person can be asked about.
            if let Some(kind) = part.access {
                assert!(access::words(kind).is_some(), "{}", part.name);
            }
        }
        // Only values can be watched.
        assert!(part("system.stats").is_some_and(|part| part.value));
        assert!(part("access.set").is_some_and(|part| !part.value));
    }

    #[test]
    fn names_apps_by_plain_directory_names() {
        assert_eq!(id(&system()).as_deref(), Some("system"));
        assert_eq!(id(Path::new("/tmp/Bad Name")), None);
        assert_eq!(id(Path::new("/")), None);
    }
}
