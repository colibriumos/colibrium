//! Records what each app may reach. Only the host reads and writes this.
use crate::{app, apps::Apps, icons, items, net};
use serde_json::{Map, Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Everything an app can ask for, and how the desktop words it to the person.
pub const KINDS: [(&str, &str); 39] = [
    (
        BACKEND,
        "run in the background at login and while its windows are closed",
    ),
    (STORAGE, "keep private app data on this computer"),
    (
        "system.stats",
        "read how busy this computer's processor and memory are",
    ),
    ("apps.list", "see which apps are installed"),
    ("apps.open", "open other apps"),
    (RUNNING, "see which programs are running"),
    ("programs.quit", "close programs that are running"),
    (LAUNCHER, "show and hide the launcher"),
    ("workspaces", "see your workspaces and switch between them"),
    ("notifications.send", "show you notifications"),
    (
        "notifications",
        "see notifications from every app and dismiss them",
    ),
    (
        "notifications.history",
        "read, mark and clear your notification history for this session",
    ),
    (
        BACKGROUND,
        "see the pictures that can go behind everything, yours among them",
    ),
    ("background.change", "change the picture behind everything"),
    (LOOK, "see the desktop's themes and which one is chosen"),
    (
        "look.change",
        "change the desktop's theme and its accent colour",
    ),
    (
        "sound",
        "see how loud this computer's sound is and where it plays",
    ),
    ("sound.change", "change how loud the sound is and mute it"),
    (
        "bluetooth",
        "see the Bluetooth devices nearby and the ones this computer knows, which can show where you are",
    ),
    (
        "bluetooth.change",
        "turn Bluetooth on and off, and pair, connect and forget devices",
    ),
    (
        "wifi",
        "see the Wi-Fi networks nearby and which one this computer is on, which can show where you are",
    ),
    (
        "wifi.change",
        "turn Wi-Fi on and off, and join, leave and forget networks",
    ),
    (
        "displays",
        "see which monitors are connected and how they are set",
    ),
    ("keys", "see the keyboard shortcuts"),
    (
        "keys.change",
        "add and remove keyboard shortcuts that open apps and programs",
    ),
    (
        "displays.change",
        "change your monitors' brightness, scale, refresh rate and place, and the size of text",
    ),
    (
        POWER,
        "lock the screen, log you out, and restart or switch off this computer",
    ),
    (
        AWAKE,
        "keep this computer from locking and sleeping by itself, and change when it does",
    ),
    (
        CLIPBOARD,
        "see what you copied lately, text and pictures, and paste it into the window you are in",
    ),
    (ITEM, "show an item in the bar"),
    (SIDEBAR, "show a tab in the sidebar"),
    (
        "bar.items",
        "show other apps' items in the bar and open what they lead to",
    ),
    (
        SOFTWARE,
        "see the software on this computer and what it can install",
    ),
    (
        COMMUNITY,
        "search the community's packages, which sends what you type to aur.archlinux.org",
    ),
    (
        CHANGE,
        "install and remove software, with your password each time",
    ),
    (NETWORK, "reach the sites it lists over the internet"),
    (MANAGE, "turn off what other apps may reach"),
    (
        SITES,
        "make an app out of a website, and remove one you made",
    ),
    (
        COMMANDS,
        "make an app out of a terminal command, and remove one you made",
    ),
];

/// Lets an app show the launcher and hide it again, as the key for it does.
/// It opens nothing else: what the person then opens is their own choice.
pub const LAUNCHER: &str = "launcher";
/// Locking the screen, ending the session, restarting and switching off.
pub const POWER: &str = "power";
/// Keeping the computer awake, and setting when it locks and sleeps by itself.
pub const AWAKE: &str = "awake";
/// Seeing what the person copied lately, and pasting one of those again.
pub const CLIPBOARD: &str = "clipboard";
/// The apps that come with the desktop and stand in the bar. Their items
/// show from the first start, until the person turns one off: a new person
/// must find Wi-Fi, the sound and the way to switch off without first
/// knowing where to ask for them. An item is a picture and a few words the
/// app wrote down, and no code of the app runs for it. What a press then
/// does is asked for like anything else.
pub const STANDING: [&str; 8] = [
    "bluetooth",
    "calendar",
    "display",
    "drawer",
    "power",
    "running",
    "sound",
    "wifi",
];
/// Seeing which programs the desktop started are still running.
pub const RUNNING: &str = "programs.running";

/// Lets an app look through the packages and apps. It changes nothing.
pub const SOFTWARE: &str = "packages";
/// Seeing the pictures that can go behind everything.
pub const BACKGROUND: &str = "background";
/// Seeing the themes and the one chosen.
pub const LOOK: &str = "look";

/// Lets an app look through the community's packages, the AUR. The words
/// of each search leave the computer, which is why it is asked for apart.
pub const COMMUNITY: &str = "packages.community";

/// Lets an app ask the desktop to install or remove a package. The desktop
/// asks the person for their password every time, on a card of its own.
pub const CHANGE: &str = "packages.change";

/// Asked for by listing sites under `network.connect`, not under `access`.
pub const NETWORK: &str = "network";

/// Asked for by describing an item under `bar`, not under `access`.
pub const ITEM: &str = "bar.item";
pub const SIDEBAR: &str = "sidebar.item";
pub const BACKEND: &str = "background.run";
pub const STORAGE: &str = "storage";

/// What a script with no window may use. It may reach the sites its app
/// lists, keep its own data, tell its own windows, set its own item in the
/// bar, send a notification and read how busy the computer is. Every other
/// kind shows something, changes something, or reads what the person and
/// their other programs do. Those wait for a window of the app, where the
/// person can see who is asking.
pub const UNSEEN: [&str; 6] = [
    NETWORK,
    STORAGE,
    BACKEND,
    ITEM,
    "notifications.send",
    "system.stats",
];

pub fn unseen(kind: &str) -> bool {
    UNSEEN.contains(&kind)
}

fn local_path(path: &str) -> bool {
    path.split('/').all(|part| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    })
}

/// A packaged ES module, never an address, command, host resource or desktop route.
pub fn backend(value: &Value) -> Option<String> {
    let path = value.as_str()?;
    (path.len() <= 240
        && (path.ends_with(".js") || path.ends_with(".mjs"))
        && !matches!(path, "desktop.js" | "kit.js" | "lit.js")
        && !path.starts_with("desktop/")
        && !path.starts_with("icons/")
        && local_path(path))
    .then(|| path.to_owned())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sidebar {
    Page(String),
    Terminal,
}

pub fn sidebar(value: &Value) -> Option<Sidebar> {
    let object = value.as_object()?;
    if object.len() != 1 {
        return None;
    }
    if value["component"] == "terminal" {
        return Some(Sidebar::Terminal);
    }
    let path = value["opens"].as_str()?;
    (path.ends_with(".html") && local_path(path)).then(|| Sidebar::Page(path.into()))
}

/// Held by apps that ship with the desktop. It is never asked for or granted.
pub const MANAGE: &str = "access.manage";
/// Making an app out of a website and removing one. A website is shown
/// with the whole network and can look like any other, so only the
/// desktop's own Websites app makes one, at the person's word.
pub const SITES: &str = "sites.change";
/// Making an app out of a command of the terminal and removing one. Such
/// an app runs what it names as the person does in a terminal, so only the
/// desktop's own Commands app makes one, at the person's word.
pub const COMMANDS: &str = "commands.change";
/// What only one app of the desktop's own may do, and which app that is.
const PLATFORM: [(&str, &str); 3] = [
    (MANAGE, "system"),
    (SITES, "websites"),
    (COMMANDS, "commands"),
];

/// The one app of the desktop's own that may do this, if it is kept to one.
pub fn kept_to(kind: &str) -> Option<&'static str> {
    let kept = PLATFORM.iter().find(|(held, _)| *held == kind);
    kept.map(|(_, app)| *app)
}

pub fn words(kind: &str) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(name, _)| *name == kind)
        .map(|(_, words)| *words)
}

/// The desktop's words for something this app asks for. Sites are named.
pub fn wording(kind: &str, manifest: &Manifest) -> Option<String> {
    match kind {
        NETWORK if !manifest.sites.is_empty() => Some(format!(
            "reach {} over the internet",
            net::names(&manifest.sites)
        )),
        // The person is told when an item wakes its app to stay fresh.
        ITEM => match manifest
            .item
            .as_ref()
            .and_then(|item| item.refresh.as_ref())
        {
            Some((_, every)) => Some(format!(
                "show an item in the bar and wake every {} to keep it fresh",
                match every / 60 {
                    0 | 1 => "minute".to_owned(),
                    minutes => format!("{minutes} minutes"),
                }
            )),
            None => words(kind).map(str::to_owned),
        },
        _ => words(kind).map(str::to_owned),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Allowed,
    Denied,
    /// No answer yet. The desktop asks the person on first use.
    Ask,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            State::Allowed => "allowed",
            State::Denied => "denied",
            State::Ask => "ask",
        }
    }

    pub fn parse(name: &str) -> Option<State> {
        [State::Allowed, State::Denied, State::Ask]
            .into_iter()
            .find(|state| state.name() == name)
    }
}

/// Where an app shows on the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Surface {
    /// A window the compositor tiles with the others.
    #[default]
    Tile,
    /// Floats over the tiles at this width and height, with the keyboard
    /// while it shows.
    Panel(i32, i32),
    /// A panel that hangs from the top of the screen, in the middle, over
    /// the bar. The desktop dims the rest of the screen while it shows, and
    /// a press out there closes it.
    Drop(i32, i32),
    /// A strip of this height along the top of the screen. Tiles keep clear of it.
    Bar(i32),
    /// A column on the right of the output, reserved across workspaces.
    Drawer,
    /// A column of this width in the top right corner, as tall as what its
    /// page holds, up to this height. It never has the keyboard.
    Corner(i32, i32),
    /// A card of this width low in the middle of the screen, as tall as
    /// what its page holds, up to this height. It never has the keyboard,
    /// and the pointer passes through it to what is underneath.
    Sign(i32, i32),
}

impl Surface {
    pub fn name(self) -> &'static str {
        match self {
            Surface::Tile => "tile",
            Surface::Panel(..) | Surface::Drop(..) => "panel",
            Surface::Bar(_) => "bar",
            Surface::Drawer => "drawer",
            Surface::Corner(..) => "corner",
            Surface::Sign(..) => "sign",
        }
    }
}

/// What an app puts in the bar. The bar draws it from this, so no code of
/// the app runs there.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Where in the bar: "left", "center" or "right".
    pub section: &'static str,
    /// A named desktop symbol or a small picture inside the app's folder.
    pub icon: Option<String>,
    /// What it says until the app sets a text of its own.
    pub text: String,
    /// The page a click opens in a card under the item. The card is as
    /// large as what the page holds, and no wider or taller than `most`.
    pub opens: Option<String>,
    pub most: (i32, i32),
    /// The page a press of the other button shows in a card under the item:
    /// the item's menu.
    pub menu: Option<String>,
    /// A page the desktop loads now and then so the app can set its text,
    /// and how many seconds apart.
    pub refresh: Option<(String, u64)>,
    /// The item is shown once for each program running in the background,
    /// with that program's name and picture, and not at all when none is.
    /// A click on such an item opens the program it stands for.
    pub each: bool,
}

/// The most a popup's card may grow if it does not say, and how often an item is
/// refreshed if it does not say: no more than once a minute, no less than
/// once a day.
pub const POPUP: (i32, i32) = (380, 420);
const EVERY: (u64, std::ops::RangeInclusive<u64>) = (900, 60..=86_400);

fn item(file: &Value, name: &str) -> Option<Item> {
    let bar = file["bar"].as_object()?;
    let page = |value: &Value| {
        value
            .as_str()
            .filter(|page| page.len() <= 100)
            .map(str::to_owned)
    };
    let section = match bar.get("section").and_then(Value::as_str) {
        Some("left") => "left",
        Some("center") => "center",
        _ => "right",
    };
    let refresh = bar.get("refresh").and_then(|refresh| {
        let every = refresh["every"].as_u64().unwrap_or(EVERY.0);
        Some((
            page(&refresh["page"])?,
            every.clamp(*EVERY.1.start(), *EVERY.1.end()),
        ))
    });
    let size = bar.get("size").unwrap_or(&Value::Null);
    Some(Item {
        section,
        icon: bar.get("icon").and_then(page),
        text: bar
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or(name)
            .to_owned(),
        opens: bar.get("opens").and_then(page),
        most: (side(size, 0, POPUP.0), side(size, 1, POPUP.1)),
        menu: bar.get("menu").and_then(page),
        refresh,
        each: bar.get("each").and_then(Value::as_str) == Some("program"),
    })
}

/// One side of a size an app gives, or `usual` if it gives none that fits.
fn side(size: &Value, index: usize, usual: i32) -> i32 {
    let asked = size[index].as_i64().filter(|side| SIDES.contains(side));
    asked.map_or(usual, |side| side as i32)
}

/// An app's picture, as its manifest names it.
#[derive(Clone, Debug, PartialEq)]
pub enum Icon {
    /// One of the desktop's icons, such as `wifi`. The desktop draws it in
    /// its own colours, so every app's picture looks of a piece.
    Named(String),
    /// A small SVG or PNG in the app's folder, such as `icon.svg`.
    Own(String),
}

/// What an app says about itself in `app.json`.
#[derive(Default)]
pub struct Manifest {
    pub name: String,
    /// The most it may ever ask for. Anything else is refused without asking.
    pub access: Vec<String>,
    /// Whether the window shows the desktop behind it where the page paints nothing.
    pub glass: bool,
    /// The only places on the internet it may ever connect to.
    pub sites: Vec<net::Site>,
    pub surface: Surface,
    pub item: Option<Item>,
    pub sidebar: Option<Sidebar>,
    pub backend: Option<String>,
    /// Its picture: an icon of the desktop's by name, or a file of its own.
    pub icon: Option<Icon>,
    /// One line on what it is for, which the launcher shows beside its name.
    pub about: String,
    /// Words a person might type when they want it, besides its name.
    pub words: Vec<String>,
    /// Whether it sets something up on the computer. The launcher says so,
    /// and there is no one app that holds every setting.
    pub settings: bool,
    /// Whether its keys, pressed while it shows, are told to its page
    /// instead of hiding it: `"again": "tell"`.
    pub again: bool,
    /// The website it is, when it is one and not pages of its own:
    /// `"site": "https://…"`. Such an app may ask for nothing.
    pub site: Option<crate::site::Site>,
    /// The command of the terminal it is, when it is one:
    /// `"command": "btop"`. Such an app may ask for nothing either.
    pub command: Option<String>,
    /// The kinds of file it shows when the person opens one:
    /// `"opens": ["image/png"]`. Only an app of the desktop's own is ever
    /// started with a file ([`crate::files`]).
    pub opens: Vec<String>,
    /// The kinds among them it writes back: `"edits": ["text/plain"]`.
    pub edits: Vec<String>,
    /// Whether its page may hold styles written by its scripts:
    /// `"styles": "inline"`. An editor component writes its colours that
    /// way. Only an app of the desktop's own is given this.
    pub styles: bool,
}

/// The most the launcher is given to search and show for one app.
const ABOUT: usize = 100;
const WORDS: (usize, usize) = (16, 30);

impl Manifest {
    /// Whether a person made it for themselves, of a website or a command.
    /// It has no page of its own, and a window that is not a page's.
    pub fn made(&self) -> bool {
        self.site.is_some() || self.command.is_some()
    }

    /// How the launcher opens it: as a tile, as a panel in the middle of
    /// the screen, or as the card under its item in the bar when it shows
    /// nowhere else. A bar, a corner and a panel that hangs from the bar,
    /// as the launcher itself does, are not opened.
    pub fn opens(&self) -> Option<&'static str> {
        let card = self.item.as_ref().is_some_and(|item| item.opens.is_some());
        match self.surface {
            _ if self.made() => Some("tile"),
            Surface::Tile => Some("tile"),
            Surface::Panel(..) => Some("panel"),
            Surface::Sign(..) if card => Some("popup"),
            _ => None,
        }
    }
}

/// The size of a panel that does not give one, and what either side may be.
const PANEL: (i32, i32) = (880, 620);
/// The width of a corner that does not give one, and the most it may grow to.
const CORNER: (i32, i32) = (440, 900);
/// The width of a sign that does not give one, and the most it may grow to.
const SIGN: (i32, i32) = (360, 240);
const SIDES: std::ops::RangeInclusive<i64> = 240..=2400;
/// The height of a bar that does not give one, and what it may be.
const BAR: i32 = 48;
const HEIGHTS: std::ops::RangeInclusive<i64> = 24..=160;

pub fn manifest(root: &Path) -> Manifest {
    let file: Value = fs::read_to_string(root.join("app.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    // A website is a stranger's page. Whatever else its manifest says, it
    // is a tile that asks for nothing, with no page, item, tab or script
    // of its own.
    if let Some(site) = crate::site::read(&file) {
        let plain = json!({ "name": file["name"], "icon": file["icon"],
            "about": file["about"], "words": file["words"] });
        return Manifest {
            site: Some(site),
            ..described(root, &plain)
        };
    }
    // A command is the same: a tile with a terminal in it, and no more.
    let id = app::id(root).unwrap_or_default();
    if let Some(command) = crate::command::read(&id, &file) {
        let plain = json!({ "name": file["name"], "icon": file["icon"],
            "about": file["about"], "words": file["words"] });
        return Manifest {
            command: Some(command),
            ..described(root, &plain)
        };
    }
    described(root, &file)
}

/// What a manifest's lines say, whatever kind of app it is.
fn described(root: &Path, file: &Value) -> Manifest {
    let name = file["name"].as_str().map(str::to_owned);
    let access = file["access"].as_array().into_iter().flatten();
    let listed = access.filter_map(|kind| kind.as_str().map(str::to_owned));
    let sites = net::sites(file);
    // Reaching the internet is asked for by naming sites, never by the bare word.
    // An item in the bar is asked for by describing it.
    let mut access: Vec<String> = listed
        .filter(|kind| kind != NETWORK && kind != ITEM && kind != SIDEBAR && kind != BACKEND)
        .collect();
    if !sites.is_empty() {
        access.push(NETWORK.to_owned());
    }
    let name = name.unwrap_or_else(|| app::id(root).unwrap_or_default());
    let item = item(file, &name);
    if item.is_some() {
        access.push(ITEM.to_owned());
    }
    let backend = backend(&file["backend"]);
    if backend.is_some() {
        access.push(BACKEND.to_owned());
    }
    let sidebar = sidebar(&file["sidebar"]);
    // Bundled tabs already belong to the drawer. Only installed pages
    // need the placement grant enforced by sidebar::tabs.
    if matches!(sidebar, Some(Sidebar::Page(_)))
        && (backend.is_some() || root.join("index.html").is_file())
        && !crate::place::shared("apps").is_some_and(|dir| root.parent() == Some(&dir))
    {
        access.push(SIDEBAR.to_owned());
    }
    let size = &file["size"];
    let about: String = file["about"].as_str().unwrap_or_default().trim().into();
    let said = file["words"].as_array().into_iter().flatten();
    let words = said
        .filter_map(|word| Some(word.as_str()?.trim().to_lowercase()))
        .filter(|word| !word.is_empty() && word.chars().count() <= WORDS.1)
        .take(WORDS.0);
    let icon = file["icon"].as_str().filter(|icon| icon.len() <= 100);
    let icon = icon.and_then(|icon| match icon.contains('.') {
        true => Some(Icon::Own(icon.to_owned())),
        false => icons::known(icon).then(|| Icon::Named(icon.to_owned())),
    });
    Manifest {
        backend,
        sidebar,
        icon,
        about: about
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(ABOUT)
            .collect(),
        words: words.collect(),
        settings: file["kind"] == "settings",
        again: file["again"] == "tell",
        name,
        access,
        site: None,
        command: None,
        opens: crate::files::opens(file),
        edits: crate::files::edits(file, &crate::files::opens(file)),
        styles: file["styles"] == "inline",
        glass: file["glass"].as_bool().unwrap_or(true),
        sites,
        surface: match file["surface"].as_str() {
            Some("panel") if file["under"] == "bar" => {
                Surface::Drop(side(size, 0, PANEL.0), side(size, 1, PANEL.1))
            }
            Some("panel") => Surface::Panel(side(size, 0, PANEL.0), side(size, 1, PANEL.1)),
            Some("drawer") => Surface::Drawer,
            Some("corner") => Surface::Corner(side(size, 0, CORNER.0), side(size, 1, CORNER.1)),
            Some("sign") => Surface::Sign(side(size, 0, SIGN.0), side(size, 1, SIGN.1)),
            Some("bar") => {
                let asked = file["height"].as_i64();
                let asked = asked.filter(|height| HEIGHTS.contains(height));
                Surface::Bar(asked.map_or(BAR, |height| height as i32))
            }
            _ => Surface::Tile,
        },
        item,
    }
}

/// The person's answers, one small file per app.
pub struct Store(PathBuf);

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store(dir)
    }

    /// Where the desktop keeps answers for this user.
    pub fn user() -> Option<Store> {
        Some(Store(crate::place::state("access")?))
    }

    pub fn dir(&self) -> &Path {
        &self.0
    }

    fn answers(&self, app: &str) -> Map<String, Value> {
        fs::read_to_string(self.0.join(format!("{app}.json")))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn state(&self, app: &str, kind: &str) -> State {
        let answers = self.answers(app);
        let answer = answers.get(kind).and_then(Value::as_str);
        answer.and_then(State::parse).unwrap_or(State::Ask)
    }

    pub fn set(&self, app: &str, kind: &str, state: State) -> io::Result<()> {
        self.set_all(app, [(kind, state)])
    }

    /// Publish one decision at a time, including all grants a backend starts with.
    pub fn set_all<'a>(
        &self,
        app: &str,
        changes: impl IntoIterator<Item = (&'a str, State)>,
    ) -> io::Result<()> {
        let mut changes = changes.into_iter().peekable();
        if changes.peek().is_none() {
            return Ok(());
        }
        if !app::valid(app) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut answers = self.answers(app);
        for (kind, state) in changes {
            if words(kind).is_none() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            match state {
                State::Ask => answers.remove(kind),
                _ => answers.insert(kind.to_owned(), state.name().into()),
            };
        }
        fs::create_dir_all(&self.0)?;
        // Replace the file in one step, so a reader never sees half of it.
        let draft = self.0.join(format!(".{app}.{}", std::process::id()));
        fs::write(&draft, Value::Object(answers).to_string())?;
        fs::rename(draft, self.0.join(format!("{app}.json")))
    }
}

/// What the desktop does with one call from an app.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Run,
    /// Show the person this question first.
    Ask(String),
    /// Tell the app why not.
    Refuse(String),
}

pub fn verdict(store: &Store, app: &str, manifest: &Manifest, kind: &str) -> Verdict {
    if words(kind).is_none() {
        return Verdict::Refuse(format!("The desktop has no access called {kind}."));
    }
    let Some(words) = wording(kind, manifest).filter(|_| listed(manifest, kind)) else {
        return Verdict::Refuse(format!("This app's app.json does not list {kind}."));
    };
    let name = &manifest.name;
    if let Some(only) = kept_to(kind) {
        return match app == only {
            true => Verdict::Run,
            false => Verdict::Refuse(format!("Only the desktop's own apps can {words}.")),
        };
    }
    match store.state(app, kind) {
        State::Allowed => Verdict::Run,
        State::Ask => Verdict::Ask(format!("{name} wants to {words}.")),
        State::Denied => Verdict::Refuse(format!(
            "{name} is not allowed to {words}. You can change this in System, under Access."
        )),
    }
}

fn listed(manifest: &Manifest, kind: &str) -> bool {
    manifest.access.iter().any(|listed| listed == kind)
}

/// What an app's manifest lists that the person can be asked about, each
/// with the desktop's words for it and the answer so far.
pub fn asked(store: &Store, app: &str, manifest: &Manifest) -> Vec<(&'static str, String, State)> {
    let asked = KINDS
        .iter()
        .filter(|(kind, _)| kept_to(kind).is_none() && listed(manifest, kind));
    asked
        .filter_map(|(kind, _)| Some((*kind, wording(kind, manifest)?, store.state(app, kind))))
        .collect()
}

/// Every app, the desktop's own and the ones the person installed, by its
/// folder name, in order.
pub fn installed(apps: &Apps) -> Vec<(String, Manifest)> {
    let roots = apps.roots().into_iter();
    let named = |root: PathBuf| {
        let id = app::id(&root)?;
        let manifest = manifest(&root);
        let opens = manifest.backend.is_some() || manifest.made();
        (opens || root.join("index.html").is_file()).then_some((id, manifest))
    };
    roots.filter_map(named).collect()
}

/// Every installed app with its name and where it shows: "tile", "panel" or "bar".
pub fn apps(apps: &Apps) -> Value {
    let brief = |(id, manifest): (String, Manifest)| {
        let kind = if manifest.settings { "settings" } else { "app" };
        // One of the desktop's icons is named. A file of the app's own is
        // asked for by the app's name, as a program's picture is.
        let glyph = match &manifest.icon {
            Some(Icon::Named(name)) => Some(name.as_str()),
            _ => None,
        };
        let root = apps.root(&id);
        let own = root.is_some_and(|root| items::own(&root, manifest.icon.as_ref()).is_some());
        json!({ "app": id, "name": manifest.name, "surface": manifest.surface.name(),
            "opens": manifest.opens(), "about": manifest.about, "words": manifest.words,
            "kind": kind, "glyph": glyph, "icon": own, "site": manifest.site.is_some(),
            "command": manifest.command.is_some() })
    };
    installed(apps)
        .into_iter()
        .filter(|(id, manifest)| {
            let page = |root: PathBuf| root.join("index.html").is_file();
            manifest.made() || apps.root(id).is_some_and(page)
        })
        .map(brief)
        .collect()
}

/// Every installed app, with what it asks for and the current answers.
pub fn list(store: &Store, apps: &Apps) -> Value {
    let apps = installed(apps).into_iter().map(|(id, manifest)| {
        let asked = manifest
            .access
            .iter()
            .filter(|kind| kept_to(kind).is_none());
        let access: Vec<Value> = asked
            .filter_map(|kind| {
                let state = store.state(&id, kind).name();
                Some(json!({ "kind": kind, "words": wording(kind, &manifest)?, "state": state }))
            })
            .collect();
        json!({ "app": id, "name": manifest.name, "access": access })
    });
    apps.collect()
}

/// An app may take access away or have the desktop ask again. Only the
/// person can allow, by answering the desktop's own question.
pub fn withdraw(store: &Store, input: &Value) -> Result<(), Refusal> {
    let field = |name| {
        input[name]
            .as_str()
            .ok_or(Refusal::Malformed("Expected app, kind and state."))
    };
    let (app, kind, state) = (field("app")?, field("kind")?, field("state")?);
    let state = match State::parse(state) {
        Some(State::Allowed) => {
            return Err(Refusal::Forbidden("Only the person can allow access."));
        }
        Some(state) if kept_to(kind).is_none() => state,
        _ => return Err(Refusal::Malformed("Expected a state of denied or ask.")),
    };
    let unknown = |_| Refusal::Malformed("No such app or access.");
    store.set(app, kind, state).map_err(unknown)
}

/// Why the desktop turned a request down: it may not, or it made no sense.
#[derive(Debug, PartialEq)]
pub enum Refusal {
    Forbidden(&'static str),
    Malformed(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn store(name: &str) -> Store {
        let dir = env::temp_dir().join(format!("clbr-access-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir)
    }

    fn monitor() -> Manifest {
        Manifest {
            name: "Monitor".into(),
            access: vec!["system.stats".into()],
            ..Manifest::default()
        }
    }

    #[test]
    fn asks_first_then_follows_the_answer() {
        let store = store("answers");
        let check = || verdict(&store, "monitor", &monitor(), "system.stats");
        assert!(matches!(check(), Verdict::Ask(question) if question.starts_with("Monitor wants")));
        store
            .set("monitor", "system.stats", State::Allowed)
            .unwrap();
        assert_eq!(check(), Verdict::Run);
        store.set("monitor", "system.stats", State::Denied).unwrap();
        assert!(matches!(check(), Verdict::Refuse(_)));
        store.set("monitor", "system.stats", State::Ask).unwrap();
        assert!(matches!(check(), Verdict::Ask(_)));
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn history_access_is_revocable_and_separate_from_banners() {
        let store = store("history");
        let history = "notifications.history";
        let manifest = Manifest {
            access: vec![history.into(), "notifications".into()],
            ..Manifest::default()
        };
        let check = |kind| verdict(&store, "drawer", &manifest, kind);
        store
            .set("drawer", "notifications", State::Allowed)
            .unwrap();
        assert!(matches!(check(history), Verdict::Ask(_)));
        store.set("drawer", history, State::Denied).unwrap();
        assert!(matches!(check(history), Verdict::Refuse(_)));
        store.set("drawer", history, State::Allowed).unwrap();
        store.set("drawer", "notifications", State::Denied).unwrap();
        assert_eq!(check(history), Verdict::Run);
        assert!(matches!(check("notifications"), Verdict::Refuse(_)));
        store.set("drawer", history, State::Denied).unwrap();
        assert!(matches!(check(history), Verdict::Refuse(_)));
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn catalog_reads_follow_grants_and_revocation() {
        let store = store("catalog");
        let manifest = Manifest {
            access: vec![SOFTWARE.into()],
            ..Manifest::default()
        };
        let check = || verdict(&store, "catalog", &manifest, SOFTWARE);
        store.set("catalog", SOFTWARE, State::Denied).unwrap();
        assert!(matches!(check(), Verdict::Refuse(_)));
        store.set("catalog", SOFTWARE, State::Allowed).unwrap();
        assert_eq!(check(), Verdict::Run);
        store.set("catalog", SOFTWARE, State::Denied).unwrap();
        assert!(matches!(check(), Verdict::Refuse(_)));
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn lists_everything_an_app_asks_for_with_each_answer() {
        let store = store("asked");
        let both = Manifest {
            name: "Both".into(),
            access: vec!["apps.list".into(), "made.up".into(), "system.stats".into()],
            ..Manifest::default()
        };
        store.set("both", "apps.list", State::Denied).unwrap();
        let asked = asked(&store, "both", &both);
        // In the desktop's own order, without what it does not know.
        let expected = [("system.stats", State::Ask), ("apps.list", State::Denied)];
        assert_eq!(
            asked
                .iter()
                .map(|(kind, _, state)| (*kind, *state))
                .collect::<Vec<_>>(),
            expected
        );
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn asks_for_the_internet_by_naming_sites() {
        let store = store("sites");
        let site = ("api.open-meteo.com".to_owned(), 443);
        let weather = |sites: Vec<net::Site>| Manifest {
            name: "Weather".into(),
            access: vec![NETWORK.into()],
            sites,
            ..Manifest::default()
        };
        let asked = asked(&store, "weather", &weather(vec![site]));
        assert_eq!(asked[0].1, "reach api.open-meteo.com over the internet");
        // The bare word in `access` names no site, so `manifest` drops it.
        let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        assert!(!listed(&manifest(&apps.join("monitor")), NETWORK));
        let installed = crate::apps::tests::installed();
        assert!(listed(&manifest(&installed.join("weather")), NETWORK));
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn an_app_describes_its_item_in_the_bar() {
        let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let weather = manifest(&crate::apps::tests::installed().join("weather"));
        let item = weather.item.clone().unwrap();
        assert_eq!(item.section, "right");
        assert_eq!(item.opens.as_deref(), Some("popup.html"));
        assert_eq!(item.refresh, Some(("refresh.html".to_owned(), 900)));
        // Describing an item is how an app asks to show one.
        assert!(listed(&weather, ITEM));
        assert_eq!(
            wording(ITEM, &weather).as_deref(),
            Some("show an item in the bar and wake every 15 minutes to keep it fresh")
        );
        let monitor = manifest(&apps.join("monitor"));
        assert!(monitor.item.is_none() && !listed(&monitor, ITEM));
        // An app cannot ask to be woken more than once a minute.
        let eager = json!({ "bar": { "refresh": { "page": "r.html", "every": 1 } } });
        assert_eq!(super::item(&eager, "Eager").unwrap().refresh.unwrap().1, 60);
        assert_eq!(super::item(&eager, "Eager").unwrap().text, "Eager");
    }

    #[test]
    fn an_app_says_where_it_shows() {
        let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let surface = |app: &str| manifest(&apps.join(app)).surface;
        // The launcher hangs under the bar. It is a panel like any other,
        // of the size it gives, and no page is given the whole screen.
        assert_eq!(surface("launcher"), Surface::Drop(780, 960));
        assert_eq!(surface("launcher").name(), "panel");
        let other = std::env::temp_dir().join(format!("clbr-panel-{}", std::process::id()));
        let _ = fs::remove_dir_all(&other);
        fs::create_dir_all(other.join("other")).unwrap();
        let asks = r#"{ "surface": "panel", "size": "screen" }"#;
        fs::write(other.join("other/app.json"), asks).unwrap();
        assert_eq!(
            manifest(&other.join("other")).surface,
            Surface::Panel(PANEL.0, PANEL.1)
        );
        fs::remove_dir_all(&other).unwrap();
        assert_eq!(surface("bar"), Surface::Bar(48));
        assert_eq!(surface("drawer"), Surface::Drawer);
        assert_eq!(surface("notifications"), Surface::Corner(440, 900));
        assert_eq!(surface("sound"), Surface::Sign(360, 240));
        assert_eq!(surface("monitor"), Surface::Tile);
        let listed = super::apps(&Apps::new(apps.clone(), None));
        let named = |name: &str| {
            let mut apps = listed.as_array().unwrap().iter();
            apps.find(|app| app["app"] == name).unwrap()["surface"].clone()
        };
        assert_eq!(named("launcher"), json!("panel"));
        assert_eq!(named("bar"), json!("bar"));
        assert_eq!(named("notifications"), json!("corner"));
        assert_eq!(named("sound"), json!("sign"));
        assert_eq!(named("monitor"), json!("tile"));
    }

    #[test]
    fn an_app_says_what_it_is_for() {
        let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let wifi = manifest(&apps.join("wifi"));
        assert!(wifi.settings && !wifi.about.is_empty());
        assert!(wifi.words.contains(&"network".to_owned()));
        // Sound shows only as the card under its item, so that is what opens.
        assert_eq!(wifi.opens(), Some("tile"));
        assert_eq!(manifest(&apps.join("sound")).opens(), Some("popup"));
        assert_eq!(manifest(&apps.join("calendar")).opens(), Some("popup"));
        assert_eq!(manifest(&apps.join("bar")).opens(), None);
        assert_eq!(manifest(&apps.join("launcher")).opens(), None);
        // A panel in the middle of the screen is opened, so the launcher lists it.
        assert_eq!(manifest(&apps.join("background")).opens(), Some("panel"));
        let listed = super::apps(&Apps::new(apps.clone(), None));
        let mut all = listed.as_array().unwrap().iter();
        let sound = all.find(|app| app["app"] == "sound").unwrap();
        assert_eq!(sound["kind"], "settings");
        // Its picture is one of the desktop's icons, by name.
        assert_eq!(sound["glyph"], "volume-2");
        assert_eq!(sound["icon"], false);
        assert_eq!(wifi.icon, Some(Icon::Named("wifi".to_owned())));
        assert_eq!(sound["opens"], "popup");
        assert!(
            sound["words"]
                .as_array()
                .unwrap()
                .contains(&json!("volume"))
        );
        // What an app says is cut to what a row can show, and to a few plain words.
        let dir = env::temp_dir().join(format!("clbr-about-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let long = json!({ "about": format!("{}\nsecond line", "a".repeat(300)),
            "words": ["  VPN ", "", 7, "w".repeat(31)], "kind": "other",
            "icon": "no-such-icon" });
        fs::write(dir.join("app.json"), long.to_string()).unwrap();
        let cut = manifest(&dir);
        assert_eq!(cut.about.len(), ABOUT);
        assert_eq!(cut.words, ["vpn"]);
        assert!(!cut.settings);
        // A name the desktop has no icon for is no picture. A name with a dot
        // is a file of the app's own.
        assert_eq!(cut.icon, None);
        fs::write(dir.join("app.json"), r#"{ "icon": "mark.svg" }"#).unwrap();
        assert_eq!(manifest(&dir).icon, Some(Icon::Own("mark.svg".to_owned())));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_answer_belongs_to_one_app() {
        let store = store("apps");
        store
            .set("monitor", "system.stats", State::Allowed)
            .unwrap();
        assert_eq!(store.state("other", "system.stats"), State::Ask);
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn refuses_what_the_manifest_does_not_list_without_asking() {
        let store = store("unlisted");
        let silent = Manifest {
            name: "Silent".into(),
            access: vec![],
            ..Manifest::default()
        };
        store.set("silent", "system.stats", State::Allowed).unwrap();
        for kind in ["system.stats", "made.up"] {
            assert!(matches!(
                verdict(&store, "silent", &silent, kind),
                Verdict::Refuse(_)
            ));
        }
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn only_the_desktops_own_apps_manage_access() {
        let store = store("manage");
        let claims = |name: &str| Manifest {
            name: name.into(),
            access: vec![MANAGE.into()],
            ..Manifest::default()
        };
        assert_eq!(
            verdict(&store, "system", &claims("System"), MANAGE),
            Verdict::Run
        );
        // Listing it is not enough, and neither is a stored answer.
        store.set("monitor", MANAGE, State::Allowed).unwrap();
        assert!(matches!(
            verdict(&store, "monitor", &claims("Monitor"), MANAGE),
            Verdict::Refuse(_)
        ));
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn only_the_websites_app_makes_an_app_of_a_website() {
        let store = store("websites");
        let claims = |name: &str| Manifest {
            name: name.into(),
            access: vec![SITES.into(), MANAGE.into(), COMMANDS.into()],
            ..Manifest::default()
        };
        assert_eq!(
            verdict(&store, "websites", &claims("Websites"), SITES),
            Verdict::Run
        );
        // Each of the desktop's apps holds its own, and not the other's.
        for (app, kind) in [
            ("system", SITES),
            ("websites", MANAGE),
            ("assistant", SITES),
            ("websites", COMMANDS),
            ("commands", SITES),
            ("assistant", COMMANDS),
            ("cmd-btop", COMMANDS),
        ] {
            store.set(app, kind, State::Allowed).unwrap();
            assert!(
                matches!(
                    verdict(&store, app, &claims("One"), kind),
                    Verdict::Refuse(_)
                ),
                "{app} {kind}"
            );
        }
        // It is not listed for the person to answer, and no app turns it off.
        assert!(asked(&store, "websites", &claims("Websites")).is_empty());
        let off = json!({ "app": "websites", "kind": SITES, "state": "denied" });
        assert!(withdraw(&store, &off).is_err());
        assert_eq!(kept_to(SITES), Some("websites"));
        assert_eq!(kept_to("apps.list"), None);
        // The same holds for the app that makes one of a command.
        let commands = Manifest {
            name: "Commands".into(),
            access: vec![COMMANDS.into()],
            ..Manifest::default()
        };
        assert_eq!(
            verdict(&store, "commands", &commands, COMMANDS),
            Verdict::Run
        );
        assert!(asked(&store, "commands", &commands).is_empty());
        let off = json!({ "app": "commands", "kind": COMMANDS, "state": "denied" });
        assert!(withdraw(&store, &off).is_err());
        assert_eq!(kept_to(COMMANDS), Some("commands"));
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn apps_can_take_access_away_but_never_allow_it() {
        let store = store("withdraw");
        let ask = |state: &str| json!({ "app": "monitor", "kind": "system.stats", "state": state });
        store
            .set("monitor", "system.stats", State::Allowed)
            .unwrap();
        assert!(matches!(
            withdraw(&store, &ask("allowed")),
            Err(Refusal::Forbidden(_))
        ));
        assert_eq!(withdraw(&store, &ask("denied")), Ok(()));
        assert_eq!(store.state("monitor", "system.stats"), State::Denied);
        assert_eq!(withdraw(&store, &ask("ask")), Ok(()));
        assert_eq!(store.state("monitor", "system.stats"), State::Ask);
        assert!(withdraw(&store, &ask("allowed")).is_err());
        assert_eq!(store.state("monitor", "system.stats"), State::Ask);
        fs::remove_dir_all(store.dir()).unwrap();
    }

    #[test]
    fn names_cannot_reach_outside_the_store() {
        let store = store("names");
        for app in ["../escape", "a/b", "", "Monitor"] {
            let input = json!({ "app": app, "kind": "system.stats", "state": "denied" });
            assert!(withdraw(&store, &input).is_err(), "{app}");
        }
        let managed = json!({ "app": "monitor", "kind": MANAGE, "state": "denied" });
        assert!(withdraw(&store, &managed).is_err());
        assert!(!store.dir().exists());
    }

    #[test]
    fn a_website_is_an_app_that_asks_for_nothing() {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let theirs = env::temp_dir().join(format!("clbr-sites-{}", std::process::id()));
        let _ = fs::remove_dir_all(&theirs);
        fs::create_dir_all(theirs.join("gmail")).unwrap();
        // It says everything an app could say. Only what a row shows is kept.
        let greedy = json!({ "name": "Gmail", "site": "https://mail.google.com/",
            "also": ["sso.example.org"], "icon": "icon.png", "about": "Mail", "words": ["mail"],
            "access": ["apps.open", "clipboard", "notifications.send"],
            "network": ["https://example.com"], "surface": "bar", "kind": "settings",
            "backend": "back.js", "sidebar": { "opens": "index.html" },
            "bar": { "text": "Gmail", "opens": "index.html" } });
        fs::write(theirs.join("gmail/app.json"), greedy.to_string()).unwrap();
        fs::write(theirs.join("gmail/index.html"), "").unwrap();
        fs::write(theirs.join("gmail/back.js"), "").unwrap();
        let read = manifest(&theirs.join("gmail"));
        let site = read.site.as_ref().unwrap();
        assert_eq!(site.address, "https://mail.google.com/");
        assert_eq!(site.also, ["sso.example.org"]);
        assert_eq!((read.name.as_str(), read.about.as_str()), ("Gmail", "Mail"));
        assert_eq!(read.icon, Some(Icon::Own("icon.png".to_owned())));
        assert!(read.access.is_empty() && read.sites.is_empty());
        assert!(read.item.is_none() && read.sidebar.is_none() && read.backend.is_none());
        assert!(read.surface == Surface::Tile && !read.settings);
        assert_eq!(read.opens(), Some("tile"));
        // It needs no page of its own to be listed, and is asked nothing.
        fs::remove_file(theirs.join("gmail/index.html")).unwrap();
        let apps = Apps::new(ours, Some(theirs.clone()));
        let listed = super::apps(&apps);
        let all = listed.as_array().unwrap().iter();
        let gmail: Vec<&Value> = all.filter(|app| app["app"] == "gmail").collect();
        assert_eq!(gmail.len(), 1);
        assert_eq!(
            (&gmail[0]["name"], &gmail[0]["opens"]),
            (&json!("Gmail"), &json!("tile"))
        );
        let store = Store::new(theirs.join("answers"));
        assert!(asked(&store, "gmail", &read).is_empty());
        // An address that is not of the web makes it no website, and with
        // no page of its own no app at all.
        let odd = json!({ "name": "Gmail", "site": "file:///etc/passwd" });
        fs::write(theirs.join("gmail/app.json"), odd.to_string()).unwrap();
        assert!(manifest(&theirs.join("gmail")).site.is_none());
        let listed = super::apps(&apps);
        assert!(
            listed
                .as_array()
                .unwrap()
                .iter()
                .all(|app| app["app"] != "gmail")
        );
        fs::remove_dir_all(&theirs).unwrap();
    }

    #[test]
    fn a_command_is_an_app_that_asks_for_nothing() {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let theirs = env::temp_dir().join(format!("clbr-commands-{}", std::process::id()));
        let _ = fs::remove_dir_all(&theirs);
        let greedy = json!({ "name": "Btop", "command": "btop --utf-force",
            "icon": "square-terminal", "about": "btop", "words": ["terminal"],
            "access": ["apps.open", "clipboard"], "network": ["https://example.com"],
            "surface": "bar", "backend": "back.js", "sidebar": { "opens": "index.html" },
            "bar": { "text": "Btop", "opens": "index.html" } });
        // The line counts only in a folder named as the desktop names one.
        for folder in ["cmd-btop", "btop"] {
            fs::create_dir_all(theirs.join(folder)).unwrap();
            fs::write(theirs.join(folder).join("app.json"), greedy.to_string()).unwrap();
            fs::write(theirs.join(folder).join("back.js"), "").unwrap();
        }
        let read = manifest(&theirs.join("cmd-btop"));
        assert_eq!(read.command.as_deref(), Some("btop --utf-force"));
        assert!(read.made() && read.site.is_none());
        assert_eq!((read.name.as_str(), read.about.as_str()), ("Btop", "btop"));
        assert_eq!(read.icon, Some(Icon::Named("square-terminal".to_owned())));
        assert!(read.access.is_empty() && read.sites.is_empty());
        assert!(read.item.is_none() && read.sidebar.is_none() && read.backend.is_none());
        assert!(read.surface == Surface::Tile && read.opens() == Some("tile"));
        let other = manifest(&theirs.join("btop"));
        assert!(other.command.is_none() && !other.made());
        assert!(other.backend.is_some() && !other.access.is_empty());
        // It needs no page of its own to be listed, and is asked nothing.
        let apps = Apps::new(ours, Some(theirs.clone()));
        let listed = super::apps(&apps);
        let all = listed.as_array().unwrap().iter();
        let found: Vec<&Value> = all.filter(|app| app["app"] == "cmd-btop").collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (&found[0]["opens"], &found[0]["command"], &found[0]["site"]),
            (&json!("tile"), &json!(true), &json!(false))
        );
        let store = Store::new(theirs.join("answers"));
        assert!(asked(&store, "cmd-btop", &read).is_empty());
        // A website's line comes first: an app is one or the other.
        let both = json!({ "name": "Both", "command": "btop", "site": "https://example.com/" });
        fs::write(theirs.join("cmd-btop/app.json"), both.to_string()).unwrap();
        let read = manifest(&theirs.join("cmd-btop"));
        assert!(read.site.is_some() && read.command.is_none());
        fs::remove_dir_all(&theirs).unwrap();
    }

    #[test]
    fn an_app_the_person_installed_is_listed_with_the_desktops_own() {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let theirs = env::temp_dir().join(format!("clbr-theirs-{}", std::process::id()));
        let _ = fs::remove_dir_all(&theirs);
        // One of the person's own, and one that took the name of the desktop's.
        for (id, name) in [("ada-tides", "Tides"), ("system", "Not System")] {
            fs::create_dir_all(theirs.join(id)).unwrap();
            let manifest = json!({ "name": name, "access": ["apps.list"] });
            fs::write(theirs.join(id).join("app.json"), manifest.to_string()).unwrap();
            fs::write(theirs.join(id).join("index.html"), "").unwrap();
        }
        let apps = Apps::new(ours, Some(theirs.clone()));
        let listed = super::apps(&apps);
        let named = |id: &str| -> Vec<Value> {
            let all = listed.as_array().unwrap().iter();
            all.filter(|app| app["app"] == id).cloned().collect()
        };
        assert_eq!(named("ada-tides").len(), 1);
        assert_eq!(named("ada-tides")[0]["name"], "Tides");
        assert_eq!(named("ada-tides")[0]["opens"], "tile");
        // The desktop's own stays the one by that name, once.
        assert_eq!(named("system").len(), 1);
        assert_eq!(named("system")[0]["name"], "System");
        let asks = list(&Store::new(theirs.join("answers")), &apps);
        let tides = asks.as_array().unwrap().iter();
        let tides: Vec<&Value> = tides.filter(|app| app["app"] == "ada-tides").collect();
        assert_eq!(tides[0]["access"][0]["state"], "ask");
        fs::remove_dir_all(&theirs).unwrap();
    }

    #[test]
    fn lists_what_each_app_asks_for() {
        let store = store("list");
        let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        store.set("monitor", "system.stats", State::Denied).unwrap();
        let listed = list(&store, &Apps::new(apps, None));
        let monitor = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|app| app["app"] == "monitor")
            .expect("the monitor app");
        assert_eq!(monitor["name"], "Monitor");
        assert_eq!(monitor["access"][0]["kind"], "system.stats");
        assert_eq!(monitor["access"][0]["state"], "denied");
        // The desktop's own standing is not something to switch off.
        let system = listed
            .as_array()
            .unwrap()
            .iter()
            .find(|app| app["app"] == "system");
        assert_eq!(system.unwrap()["access"], json!([]));
        fs::remove_dir_all(store.dir()).unwrap();
    }
}
