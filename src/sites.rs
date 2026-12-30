//! Making an app out of a website, and taking one away again.
//!
//! A person gives an address in the desktop's own Websites app. The desktop
//! looks the site up for its name and its picture, and on the person's word
//! writes a folder that holds those and the address. That folder is the
//! whole of such an app, as [`crate::site`] shows it.
//!
//! The site is looked up by the web engine, in a program of its own that
//! shows no window and keeps nothing. The page is loaded as a browser loads
//! it and asked for its name and picture. So a stranger's page is read, and
//! its picture drawn, only where the engine holds them. The desktop takes
//! back a line of words and a small PNG the engine made.
//!
//! Only the desktop's own Websites app may ask for any of this. An app that
//! could make one could put a look-alike of a person's bank among their
//! apps under the bank's name.
use crate::{access, apps::Apps, items, made, site};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    io,
    path::PathBuf,
    rc::Rc,
    time::Duration,
};
use webkit6::{
    LoadEvent, NavigationPolicyDecision, NetworkError, NetworkSession, PolicyDecisionType,
    ResponsePolicyDecision, WebView, prelude::*,
};

pub use made::{CALLED, called};
/// What the name of every such app's folder starts with, so that none is
/// in the way of an app the person installs later.
const START: &str = "site-";
/// The file its picture is kept in.
const PICTURE: &str = "icon.png";
/// The picture of one whose site gave none.
const PLAIN: &str = "globe";
/// The most either side of a picture may be, in pixels.
const SIDE: u32 = 512;
/// How long a page is left alone after it loaded, for what it does next: a
/// script that sends the window on, a picture that comes late.
const SETTLE: Duration = Duration::from_millis(800);
/// How long a site gets to show a page at all, and how long its page gets
/// to answer.
const LONGEST: Duration = Duration::from_secs(20);
const ANSWER: Duration = Duration::from_secs(10);
/// The most the page's answer may weigh, and how many hosts of the way to
/// the page are kept.
const SAID: usize = 200_000;
const WAY: usize = 32;
/// How many hosts on the way are asked for a picture of their own, and how
/// long each gets.
const OTHERS: usize = 2;
const OTHER: Duration = Duration::from_secs(5);
/// The script world the page is asked in, which its own scripts cannot reach.
const WORLD: &str = "clbr-look";

/// What a person typed as an address, made whole: `gmail.com` is
/// `https://gmail.com`. Nothing if it is no address of the web.
pub fn typed(text: &str) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(char::is_whitespace) {
        return None;
    }
    let whole = match text.contains("://") {
        true => text.to_owned(),
        false => format!("https://{text}"),
    };
    site::read(&json!({ "site": whole })).map(|site| site.address)
}

/// Whether this is a PNG that may be an app's picture: small in bytes and
/// in pixels. Only its first lines are read.
pub fn picture(data: &[u8]) -> bool {
    let fits = |side: u32| (1..=SIDE).contains(&side);
    data.len() as u64 <= items::ICON
        && png::Decoder::new(io::Cursor::new(data))
            .read_info()
            .is_ok_and(|reader| fits(reader.info().width) && fits(reader.info().height))
}

/// The folder of the person's app by this name if it is a website, with
/// what its manifest says.
fn mine(apps: &Apps, id: &str) -> Option<(PathBuf, access::Manifest)> {
    made::folder(apps, id).filter(|(_, manifest)| manifest.site.is_some())
}

/// Whether a person has made an app of a website under this name.
pub fn made(apps: &Apps, id: &str) -> bool {
    mine(apps, id).is_some()
}

/// Every website the person made an app of: what the list of apps says of
/// each, and its address.
pub fn list(apps: &Apps) -> Value {
    let all = access::installed(apps).into_iter();
    let sites = all.filter_map(|(id, manifest)| {
        let site = manifest.site.as_ref()?;
        let (root, _) = mine(apps, &id)?;
        let mut brief = made::brief(&id, &root, &manifest);
        brief["address"] = json!(site.address);
        brief["host"] = json!(site::host(&site.address));
        brief["also"] = json!(site.also);
        Some(brief)
    });
    sites.collect()
}

/// Writes the app: a folder among the person's apps with the name, the
/// address and the picture. Answers with the folder's name.
pub fn add(
    apps: &Apps,
    name: &str,
    site: &site::Site,
    icon: Option<&[u8]>,
) -> Result<String, String> {
    let lost = "The desktop could not find the folder your apps are kept in.";
    let name = called(name).ok_or("Give it a name.")?;
    let host = site::host(&site.address).ok_or("That is not an address of the web.")?;
    if let Some(why) = made::taken(apps, &name) {
        return Err(why);
    }
    let left =
        |id: &str| site::folders(id).is_some_and(|(state, cache)| state.exists() || cache.exists());
    let id = made::id(apps, START, &[&name, &host], &left).ok_or(lost)?;
    let icon = icon.filter(|data| picture(data));
    // The site's name stands beside the app's wherever the app is listed.
    let mut manifest = json!({ "name": name, "about": host, "words": ["website", host],
        "icon": icon.map_or(PLAIN, |_| PICTURE), "site": site.address });
    if !site.also.is_empty() {
        manifest["also"] = json!(site.also);
    }
    made::lay(apps, &id, &manifest, icon.map(|data| (PICTURE, data)))?;
    Ok(id)
}

/// Takes the app away: closes it if it is open, and removes its folder and
/// the sign-in and cache the site kept on this computer. Answers with what
/// it was called.
pub fn remove(apps: &Apps, id: &str) -> Result<String, String> {
    take(apps, id, site::folders(id), &made::stop)
}

fn take(
    apps: &Apps,
    id: &str,
    kept: Option<(PathBuf, PathBuf)>,
    stop: &dyn Fn(&str),
) -> Result<String, String> {
    let none = "No website of yours is an app under that name.";
    let (root, manifest) = mine(apps, id).ok_or(none)?;
    let name = manifest.name;
    stop(id);
    let gone = made::gone;
    gone(&root).map_err(|why| format!("{name} could not be removed: {why}."))?;
    for folder in kept.into_iter().flat_map(|(state, cache)| [state, cache]) {
        gone(&folder).map_err(|why| {
            format!("{name} is removed, but what it kept on this computer is not: {why}.")
        })?;
    }
    Ok(name)
}

/// What looking a site up found.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    /// The address as it was asked for.
    pub address: String,
    pub name: String,
    /// Hosts on the way from the address to its first page that are not the
    /// site's by name: `mail.google.com` for `gmail.com`. A link to one
    /// stays in the app's window.
    pub also: Vec<String>,
    /// The picture, as a PNG.
    pub icon: Option<Vec<u8>>,
}

/// Reads what the program that looked wrote. It read a stranger's page, so
/// every part is checked again here: a name is cut to a name's length, a
/// host has to be one, and a picture has to be a small PNG.
pub fn looked(address: &str, said: &str) -> Result<Looked, String> {
    let nothing = "The site could not be looked up.";
    let said: Value = serde_json::from_str(said.trim()).map_err(|_| nothing)?;
    if let Some(why) = said["error"].as_str() {
        let why: String = why.chars().filter(|c| !c.is_control()).take(200).collect();
        return Err(why);
    }
    let host = site::host(address).ok_or(nothing)?;
    let alone = site::Site {
        address: address.to_owned(),
        also: Vec::new(),
    };
    let scope = site::Scope::new(&alone).ok_or(nothing)?;
    let mut also: Vec<String> = Vec::new();
    let way = said["hosts"].as_array().into_iter().flatten();
    for each in way.filter_map(Value::as_str) {
        let each = each.to_ascii_lowercase();
        let new = site::hostname(&each) && !scope.holds(&each) && !also.contains(&each);
        if new && also.len() < site::ALSO {
            also.push(each);
        }
    }
    let name = said["name"].as_str().and_then(called);
    let icon = said["icon"].as_str().map(glib::base64_decode);
    Ok(Looked {
        address: address.to_owned(),
        name: name.unwrap_or_else(|| host.strip_prefix("www.").unwrap_or(&host).to_owned()),
        also,
        icon: icon.filter(|data| picture(data)),
    })
}

/// What both questions to a page begin with: how a picture is drawn again
/// by the engine, as a PNG no heavier than an app's picture may be, at the
/// largest side that is light enough.
const DRAW: &str = r#"
const most = 32 * 1024, want = 128;
const drawn = (picture, side) => {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = side;
  const pen = canvas.getContext("2d");
  const wide = picture.naturalWidth || side, high = picture.naturalHeight || side;
  const scale = Math.min(side / wide, side / high);
  pen.imageSmoothingQuality = "high";
  pen.drawImage(picture, (side - wide * scale) / 2, (side - high * scale) / 2, wide * scale, high * scale);
  return canvas.toDataURL("image/png");
};
const fit = picture => {
  const size = Math.max(picture.naturalWidth, picture.naturalHeight) || want;
  const sides = [128, 96, 64, 48, 32].filter(side => side <= size);
  try {
    for (const side of sides.length ? sides : [size]) {
      const icon = drawn(picture, side);
      if (icon.startsWith("data:image/png;base64,") && icon.length * 3 / 4 <= most) return { icon, size };
    }
  } catch {}
  return null;
};
"#;

/// What the site's page is asked, as the body of a function that may wait.
/// It answers with one line: the site's name, its picture, and how many
/// pixels wide the picture was. A picture another site holds, and does not
/// let be read, gives nothing here.
const ASK: &str = r#"
const text = said => String(said ?? "").replace(/\s+/g, " ").trim();
const meta = query => text(document.querySelector(query)?.getAttribute("content"));
const found = [];
const add = (address, size) => {
  try {
    const url = new URL(address, document.baseURI);
    // A page may carry its picture written out in the link itself.
    const web = /^https?:$/.test(url.protocol) || (url.href.startsWith("data:image/") && url.href.length < 500000);
    if (web && !found.some(each => each.url === url.href)) found.push({ url: url.href, size });
  } catch {}
};
const sized = said => Math.max(0, ...text(said).split(" ").map(part => parseInt(part, 10) || 0));
let named = "";
const listed = document.querySelector('link[rel~="manifest" i][href]');
if (listed) {
  try {
    const got = await fetch(listed.href, { credentials: "omit", signal: AbortSignal.timeout(4000) });
    const said = await got.json();
    named = text(said.short_name) || text(said.name);
    for (const icon of Array.from(said.icons ?? []).slice(0, 24)) {
      const purpose = text(icon.purpose);
      if (purpose && !/\bany\b/.test(purpose)) continue;
      add(new URL(icon.src, listed.href).href, /svg/.test(text(icon.type)) ? 1024 : sized(icon.sizes) || 64);
    }
  } catch {}
}
for (const each of document.querySelectorAll('link[rel~="apple-touch-icon" i][href], link[rel~="apple-touch-icon-precomposed" i][href]'))
  add(each.href, sized(each.getAttribute("sizes")) || 180);
for (const each of document.querySelectorAll('link[rel~="icon" i][href]'))
  add(each.href, /svg/.test(each.type + " " + each.href.slice(0, 200)) ? 1024 : sized(each.getAttribute("sizes")) || 32);
add("/favicon.ico", 16);
const enough = each => (each.size >= want ? 0 : 1);
found.sort((a, b) => enough(a) - enough(b) || (enough(a) ? b.size - a.size : a.size - b.size));
const load = url => new Promise(done => {
  const picture = new Image();
  picture.crossOrigin = "anonymous";
  picture.onload = () => done(picture);
  picture.onerror = () => done(null);
  setTimeout(() => done(null), 4000);
  picture.src = url;
});
let icon = null, size = 0;
for (const each of found.slice(0, 8)) {
  const picture = await load(each.url);
  const made = picture && fit(picture);
  if (made && made.size > size) ({ icon, size } = made);
  if (size >= want) break;
}
const title = text(document.title).split(/\s+[-|·•—–]\s+|:\s+/)[0];
const name = named || meta('meta[name="application-name" i]') || meta('meta[property="og:site_name" i]')
  || meta('meta[name="apple-mobile-web-app-title" i]') || title;
return JSON.stringify({ name: name.slice(0, 200), icon, size });
"#;

/// What a picture is asked when the window was sent straight to one: the
/// same line, without a name.
const SHOWN: &str = r#"
if (!String(document.contentType).startsWith("image/")) return "";
const picture = document.images?.[0];
if (!picture) return "";
try { await picture.decode(); } catch { return ""; }
return JSON.stringify(fit(picture) ?? {});
"#;

/// What was found so far.
struct Found {
    name: Option<String>,
    /// The picture as the engine wrote it, without what such a line starts with.
    icon: Option<String>,
    /// How many pixels wide the picture was where it came from.
    size: u64,
}

/// What such a line starts with.
const PNG: &str = "data:image/png;base64,";

/// A picture and its size, out of a line a page answered with.
fn drawn(said: Option<String>) -> (Value, Option<String>, u64) {
    let said = said.filter(|said| said.len() <= SAID);
    let said: Value = said
        .and_then(|said| serde_json::from_str(&said).ok())
        .unwrap_or_default();
    let icon = said["icon"]
        .as_str()
        .and_then(|icon| icon.strip_prefix(PNG));
    let icon = icon.map(str::to_owned);
    let size = said["size"].as_u64().filter(|_| icon.is_some());
    (said, icon, size.unwrap_or(0))
}

/// One look at a site, in the program that looks.
struct Looking {
    view: WebView,
    wait: glib::MainLoop,
    /// The hosts the window was at on its way, in order.
    hosts: RefCell<Vec<String>>,
    /// Whether any page of the site showed.
    landed: Cell<bool>,
    /// Counts the loads, so a wait that began before the last one ends
    /// nothing.
    turn: Cell<u32>,
    asked: Cell<bool>,
    /// What the site's page gave, once it has answered.
    found: RefCell<Option<Found>>,
    /// The hosts on the way whose own picture is still to be looked at, and
    /// which look this is: none before the page answered.
    others: RefCell<Vec<String>>,
    other: Cell<u32>,
    said: RefCell<Option<Value>>,
}

impl Looking {
    fn seen(&self) {
        let host = self.view.uri().and_then(|uri| site::host(&uri));
        let mut hosts = self.hosts.borrow_mut();
        if let Some(host) = host.filter(|host| !hosts.contains(host) && hosts.len() < WAY) {
            hosts.push(host);
        }
    }

    /// The first answer stands.
    fn end(&self, said: Value) {
        let mut kept = self.said.borrow_mut();
        if kept.is_none() {
            *kept = Some(said);
            self.wait.quit();
        }
    }

    /// Ends with why not, or with what the page gave if it had answered.
    fn fail(&self, why: String) {
        match self.found.borrow().is_some() {
            true => self.finish(),
            false => self.end(json!({ "error": why })),
        }
    }

    fn finish(&self) {
        let found = self.found.borrow();
        let Some(found) = found.as_ref() else { return };
        let hosts = self.hosts.borrow().clone();
        self.end(json!({ "name": found.name, "hosts": hosts, "icon": found.icon }));
    }

    /// Asks the page once it has been still for a moment.
    fn settle(self: &Rc<Self>) {
        let (this, turn) = (self.clone(), self.turn.get());
        glib::timeout_add_local_once(SETTLE, move || {
            if this.turn.get() == turn {
                this.ask();
            }
        });
    }

    fn ask(self: &Rc<Self>) {
        if self.asked.replace(true) {
            return;
        }
        let this = self.clone();
        glib::timeout_add_local_once(ANSWER, move || this.answer(None));
        let this = self.clone();
        self.view.call_async_javascript_function(
            &format!("{DRAW}{ASK}"),
            None,
            Some(WORLD),
            None,
            gio::Cancellable::NONE,
            move |found| this.answer(found.ok().map(|found| found.to_str().to_string())),
        );
    }

    /// Keeps what the page said, or what the engine itself knows of the
    /// page when it said nothing.
    fn answer(self: &Rc<Self>, said: Option<String>) {
        if self.found.borrow().is_some() {
            return;
        }
        let (said, icon, size) = drawn(said);
        let name = said["name"].as_str().filter(|name| !name.is_empty());
        let name = name.map(str::to_owned);
        let name = name.or_else(|| self.view.title().map(|title| title.to_string()));
        let small = || {
            let small = self.view.favicon()?;
            let side = small.width().max(small.height()) as u64;
            Some((
                glib::base64_encode(&small.save_to_png_bytes()).to_string(),
                side,
            ))
        };
        let (icon, size) = match icon {
            Some(icon) => (Some(icon), size),
            None => small().map_or((None, 0), |(icon, side)| (Some(icon), side)),
        };
        // An address may lead to a page elsewhere, as one that asks for a
        // sign-in first, whose picture is not the site's. So each host on
        // the way is asked for its own, the nearest first.
        let here = self.view.uri().and_then(|uri| site::host(&uri));
        let way = self.hosts.borrow().clone();
        let others = way.into_iter().filter(|host| Some(host) != here.as_ref());
        let mut others: Vec<String> = others.collect();
        others.drain(..others.len().saturating_sub(OTHERS));
        self.others.replace(others);
        self.found.replace(Some(Found { name, icon, size }));
        self.next();
    }

    /// Sends the window to the picture the next host on the way keeps
    /// where every site may keep one, or ends when none is left.
    fn next(self: &Rc<Self>) {
        let Some(host) = self.others.borrow_mut().pop() else {
            return self.finish();
        };
        let other = self.other.get() + 1;
        self.other.set(other);
        let this = self.clone();
        glib::timeout_add_local_once(OTHER, move || {
            if this.other.get() == other {
                this.next();
            }
        });
        self.view.load_uri(&format!("https://{host}/favicon.ico"));
    }

    /// Asks the picture the window was sent to.
    fn shown(self: &Rc<Self>) {
        let (this, other) = (self.clone(), self.other.get());
        self.view.call_async_javascript_function(
            &format!("{DRAW}{SHOWN}"),
            None,
            Some(WORLD),
            None,
            gio::Cancellable::NONE,
            move |found| {
                if this.other.get() != other {
                    return;
                }
                let (_, icon, size) = drawn(found.ok().map(|found| found.to_str().to_string()));
                // The page's own picture stands when this one is no larger.
                let kept = this.found.borrow().as_ref().map_or(0, |kept| kept.size);
                match icon.filter(|_| size > kept) {
                    Some(icon) => {
                        if let Some(kept) = this.found.borrow_mut().as_mut() {
                            kept.icon = Some(icon);
                        }
                        this.finish();
                    }
                    None => this.next(),
                }
            },
        );
    }
}

/// Looks a site up and writes what it found on one line: `{ name, hosts,
/// icon }`, or `{ error }` with why not, in words for the person. No window
/// shows, no sound plays, nothing is saved and nothing the page asks for is
/// given. This runs as a program of its own, which the Websites app's host
/// starts: that host has no network.
pub fn look(address: &str) -> glib::ExitCode {
    let said = match typed(address).filter(|whole| whole == address) {
        Some(address) if gtk::init().is_ok() => find(&address),
        Some(_) => json!({ "error": "The desktop could not look the site up." }),
        None => json!({ "error": "That is not an address of the web." }),
    };
    println!("{said}");
    glib::ExitCode::SUCCESS
}

fn find(address: &str) -> Value {
    let host = site::host(address).unwrap_or_default();
    let session = NetworkSession::new_ephemeral();
    if let Some(data) = session.website_data_manager() {
        data.set_favicons_enabled(true);
    }
    session.connect_download_started(|_, download| download.cancel());
    let settings = webkit6::Settings::new();
    settings.set_media_playback_requires_user_gesture(true);
    let view = WebView::builder()
        .network_session(&session)
        .settings(&settings)
        .build();
    view.set_is_muted(true);
    let looking = Rc::new(Looking {
        view: view.clone(),
        wait: glib::MainLoop::new(None, false),
        hosts: RefCell::default(),
        landed: Cell::new(false),
        turn: Cell::new(0),
        asked: Cell::new(false),
        found: RefCell::default(),
        others: RefCell::default(),
        other: Cell::new(0),
        said: RefCell::default(),
    });
    view.connect_load_changed({
        let looking = looking.clone();
        move |_, event| match (event, looking.other.get() > 0) {
            // The window is at a picture, which is not on the way to the site.
            (LoadEvent::Finished, true) => looking.shown(),
            (_, true) => {}
            (LoadEvent::Started | LoadEvent::Redirected, _) => {
                looking.turn.set(looking.turn.get() + 1);
                looking.seen();
            }
            (LoadEvent::Committed, _) => {
                looking.landed.set(true);
                looking.seen();
            }
            (LoadEvent::Finished, _) => looking.settle(),
            _ => {}
        }
    });
    view.connect_load_failed({
        let (looking, host) = (looking.clone(), host.clone());
        move |_, _, _, error| {
            // A load another took the place of is no failure.
            if error.matches(NetworkError::Cancelled) || looking.landed.get() {
                return true;
            }
            looking.fail(
                match error.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange) {
                    true => "That address gives a file, not a page.".to_owned(),
                    false => format!(
                        "{host} could not be reached. Check the address and the connection."
                    ),
                },
            );
            true
        }
    });
    view.connect_load_failed_with_tls_errors({
        let (looking, host) = (looking.clone(), host.clone());
        move |_, _, _, _| {
            if !looking.landed.get() {
                looking.fail(format!(
                    "{host} could not prove that it is {host}, so nothing was read from it."
                ));
            }
            true
        }
    });
    view.connect_web_process_terminated({
        let looking = looking.clone();
        move |_, _| looking.fail("The page stopped before it could be read.".to_owned())
    });
    view.connect_decide_policy(|_, decision, kind| match kind {
        // What cannot be shown is not saved.
        PolicyDecisionType::Response => {
            let shown = decision
                .downcast_ref::<ResponsePolicyDecision>()
                .is_none_or(|decision| decision.is_mime_type_supported());
            if !shown {
                decision.ignore();
            }
            !shown
        }
        PolicyDecisionType::NewWindowAction => {
            decision.ignore();
            true
        }
        // Only the web is followed: no other program is started.
        _ => {
            let action = decision
                .downcast_ref::<NavigationPolicyDecision>()
                .and_then(|decision| decision.navigation_action());
            let to = action.and_then(|action| action.request()?.uri());
            let inner = ["about:", "blob:", "data:", "javascript:"];
            let web = to.is_none_or(|to| {
                site::host(&to).is_some() || inner.iter().any(|start| to.starts_with(start))
            });
            if !web {
                decision.ignore();
            }
            !web
        }
    });
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    // A page's own dialogs are answered at once, and none shows.
    view.connect_script_dialog(|_, _| true);
    glib::timeout_add_local_once(LONGEST, {
        let (looking, host) = (looking.clone(), host.clone());
        move || match (looking.found.borrow().is_some(), looking.landed.get()) {
            (true, _) => looking.finish(),
            (_, true) => looking.ask(),
            _ => looking.fail(format!("{host} took too long to answer.")),
        }
    });
    view.load_uri(address);
    looking.wait.run();
    let said = looking.said.take();
    said.unwrap_or_else(|| json!({ "error": "The site could not be looked up." }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folders;
    use std::fs;

    fn site(address: &str, also: &[&str]) -> site::Site {
        site::Site {
            address: address.to_owned(),
            also: also.iter().map(|host| (*host).to_owned()).collect(),
        }
    }

    fn png(side: u32) -> Vec<u8> {
        let mut file = Vec::new();
        let mut packer = png::Encoder::new(&mut file, side, side);
        packer.set_color(png::ColorType::Grayscale);
        let mut writer = packer.write_header().unwrap();
        writer
            .write_image_data(&vec![0; (side * side) as usize])
            .unwrap();
        drop(writer);
        file
    }

    #[test]
    fn what_a_person_types_is_made_a_whole_address() {
        assert_eq!(typed(" gmail.com "), Some("https://gmail.com".into()));
        assert_eq!(
            typed("http://127.0.0.1:8765/a?b=1"),
            Some("http://127.0.0.1:8765/a?b=1".into())
        );
        assert_eq!(
            typed("nas:8080/files"),
            Some("https://nas:8080/files".into())
        );
        for none in [
            "",
            "   ",
            "two words.com",
            "ftp://example.com",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "mailto:someone@example.com",
            "https://name:word@example.com",
            "https://",
        ] {
            assert_eq!(typed(none), None, "{none}");
        }
    }

    #[test]
    fn only_a_small_png_is_a_picture() {
        assert!(picture(&png(64)));
        assert!(!picture(&png(SIDE + 1)));
        assert!(!picture(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"));
        assert!(!picture(&[]));
        let mut heavy = png(16);
        heavy.resize(items::ICON as usize + 1, 0);
        assert!(!picture(&heavy));
    }

    #[test]
    fn an_app_is_written_listed_and_taken_away() {
        let (dir, apps) = folders("add");
        let gmail = site("https://gmail.com", &["mail.google.com"]);
        let id = add(&apps, " Gmail ", &gmail, Some(&png(32))).unwrap();
        assert_eq!(id, "site-gmail");
        let root = apps.theirs().unwrap().join(&id);
        let manifest = access::manifest(&root);
        assert_eq!(manifest.name, "Gmail");
        assert_eq!(manifest.site, Some(gmail.clone()));
        assert_eq!(manifest.about, "gmail.com");
        assert!(manifest.access.is_empty());
        assert_eq!(manifest.icon, Some(access::Icon::Own("icon.png".into())));
        assert!(made(&apps, &id) && !made(&apps, "system") && !made(&apps, "none"));
        let listed = list(&apps);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["app"], "site-gmail");
        assert_eq!(listed[0]["address"], "https://gmail.com");
        assert_eq!(listed[0]["host"], "gmail.com");
        assert_eq!(listed[0]["icon"], true);
        // Nothing half made is left beside it.
        let beside = fs::read_dir(apps.theirs().unwrap()).unwrap().count();
        assert_eq!(beside, 1);
        // What the site kept goes with it, and it is closed first.
        let kept = (dir.join("state"), dir.join("cache"));
        fs::create_dir_all(kept.0.join("deep")).unwrap();
        let stopped = Cell::new(false);
        let stop = |id: &str| stopped.set(id == "site-gmail");
        assert_eq!(
            take(&apps, &id, Some(kept.clone()), &stop),
            Ok("Gmail".into())
        );
        assert!(stopped.get() && !root.exists() && !kept.0.exists());
        assert_eq!(list(&apps), json!([]));
        assert!(take(&apps, &id, None, &|_| {}).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_site_with_no_picture_gets_the_desktops_and_no_name_twice() {
        let (dir, apps) = folders("plain");
        let example = site("https://example.com/", &[]);
        // What is no picture is left out, and the app is made all the same.
        let id = add(&apps, "Example", &example, Some(b"not a picture")).unwrap();
        let root = apps.theirs().unwrap().join(&id);
        assert!(!root.join(PICTURE).exists());
        assert_eq!(
            access::manifest(&root).icon,
            Some(access::Icon::Named("globe".into()))
        );
        assert_eq!(list(&apps)[0]["glyph"], "globe");
        // Not a second one of that name, and never the name of the desktop's own.
        assert!(add(&apps, "example", &example, None).is_err());
        assert!(add(&apps, "System", &example, None).is_err());
        assert!(add(&apps, "  ", &example, None).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_website_of_the_persons_is_taken_away() {
        let (dir, apps) = folders("take");
        let theirs = apps.theirs().unwrap().to_owned();
        // An app with pages of its own, which a person installed.
        fs::create_dir_all(theirs.join("weather")).unwrap();
        fs::write(theirs.join("weather/app.json"), r#"{"name":"Weather"}"#).unwrap();
        fs::write(theirs.join("weather/index.html"), "").unwrap();
        // A folder that leads to a website app elsewhere.
        let example = site("https://example.com/", &[]);
        let id = add(&apps, "Example", &example, None).unwrap();
        std::os::unix::fs::symlink(theirs.join(&id), theirs.join("site-link")).unwrap();
        for not in ["weather", "system", "site-link", "..", "", "Site-Example"] {
            assert!(take(&apps, not, None, &|_| {}).is_err(), "{not}");
        }
        assert!(theirs.join("weather/index.html").exists() && theirs.join(&id).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_the_look_found_is_checked_again() {
        let picture = glib::base64_encode(&png(48)).to_string();
        let said = json!({ "name": "  Gmail\n", "icon": picture,
            "hosts": ["gmail.com", "mail.google.com", "accounts.google.com", "MAIL.google.com",
                "www.gmail.com", "not a host", 7] });
        let found = looked("https://gmail.com", &said.to_string()).unwrap();
        assert_eq!(found.name, "Gmail");
        assert_eq!(found.also, ["mail.google.com", "accounts.google.com"]);
        assert_eq!(found.icon, Some(png(48)));
        // With no name the site's own stands in, and what is no picture is dropped.
        let bare = json!({ "name": "", "icon": "bm90IGEgcGljdHVyZQ==", "hosts": [] });
        let found = looked("https://www.example.com/a", &bare.to_string()).unwrap();
        assert_eq!((found.name.as_str(), found.icon), ("example.com", None));
        assert!(found.also.is_empty());
        let failed = json!({ "error": "example.com could not be reached.\u{7}" });
        assert_eq!(
            looked("https://example.com", &failed.to_string()),
            Err("example.com could not be reached.".into())
        );
        assert!(looked("https://example.com", "").is_err());
        assert!(looked("https://example.com", "<html>").is_err());
    }
}
