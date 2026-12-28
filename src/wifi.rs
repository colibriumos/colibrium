//! Wi-Fi. NetworkManager finds the networks, joins them and keeps their
//! passwords. The desktop asks it over the system bus, so a password is
//! never on a command line, and hears of every change from its signals.
//! A page is told the names of networks and how well they are heard. It is
//! never told a saved password, or the address of an access point.
use futures_channel::oneshot;
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    rc::Rc,
    time::Duration,
};

const NM: &str = "org.freedesktop.NetworkManager";
const ROOT: &str = "/org/freedesktop/NetworkManager";
const SAVED: &str = "/org/freedesktop/NetworkManager/Settings";
const SAVING: &str = "org.freedesktop.NetworkManager.Settings";
const KEPT: &str = "org.freedesktop.NetworkManager.Settings.Connection";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const RADIO: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const POINT: &str = "org.freedesktop.NetworkManager.AccessPoint";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";

/// NetworkManager's number for a Wi-Fi card among its devices.
const WIFI: u32 = 2;
/// Names the card to use on a computer with more than one. Without it the
/// first one NetworkManager lists is used.
const WHICH: &str = "CLBR_WIFI_DEVICE";

/// The most networks a page is told of, strongest first.
const MOST: usize = 40;
/// How long a change is waited on before the networks are read again, so
/// that many changes at once are read once.
const SETTLE: Duration = Duration::from_millis(250);
/// How long a network may take to let this computer in.
const PATIENCE: Duration = Duration::from_secs(45);

/// The device's states, as NetworkManager numbers them.
const PREPARING: u32 = 40;
const NEEDS_KEY: u32 = 60;
const JOINED: u32 = 100;
const FAILED: u32 = 120;
/// Its reason for a failure when nobody gave it the password it wanted.
const NO_KEY: u32 = 7;

/// How a network keeps others out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lock {
    /// Anyone may join.
    Open,
    /// One password for everyone. `newest` is true where only WPA3 is offered.
    Password { newest: bool },
    /// A name and a password for each person, as at a workplace.
    Enterprise,
    /// WEP, which keeps nothing private.
    Old,
}

impl Lock {
    fn name(self) -> &'static str {
        match self {
            Lock::Open => "open",
            Lock::Password { .. } => "password",
            Lock::Enterprise => "enterprise",
            Lock::Old => "wep",
        }
    }
}

/// Reads how a network is locked from what its access point announces:
/// its flags, and the keys it offers under WPA and under WPA2 or WPA3.
pub fn lock(flags: u32, wpa: u32, rsn: u32) -> Lock {
    const PRIVATE: u32 = 0x1;
    const SHARED: u32 = 0x100;
    const EACH: u32 = 0x200 | 0x2000;
    const NEWEST: u32 = 0x400;
    const UNASKED: u32 = 0x800 | 0x1000;
    let offered = wpa | rsn;
    if offered & (SHARED | NEWEST) != 0 {
        Lock::Password {
            newest: offered & SHARED == 0,
        }
    } else if offered & EACH != 0 {
        Lock::Enterprise
    } else if offered & UNASKED != 0 || flags & PRIVATE == 0 {
        // A network that encrypts without asking for anything is joined like an open one.
        Lock::Open
    } else {
        Lock::Old
    }
}

/// One access point in range.
#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub path: String,
    pub ssid: Vec<u8>,
    /// From 0 to 100.
    pub strength: u8,
    pub lock: Lock,
}

/// A network's name as a person reads it. Names are bytes, and one that is
/// not text is shown as nearly as it can be.
pub fn named(ssid: &[u8]) -> String {
    String::from_utf8_lossy(ssid).into_owned()
}

/// The networks in range as a page is told of them: one line for each
/// name, with the strongest access point's strength. The one in use comes
/// first, then the saved ones, then the rest by strength. `using` is the
/// name in use or being joined, and `joined` whether it has been.
pub fn nearby(
    points: &[Point],
    known: &HashSet<Vec<u8>>,
    using: Option<&[u8]>,
    joined: bool,
) -> Vec<Value> {
    let mut best: Vec<&Point> = Vec::new();
    for point in points.iter().filter(|point| !point.ssid.is_empty()) {
        match best.iter_mut().find(|other| other.ssid == point.ssid) {
            Some(other) if other.strength < point.strength => *other = point,
            Some(_) => {}
            None => best.push(point),
        }
    }
    let rank = |point: &Point| {
        let used = using == Some(point.ssid.as_slice());
        (!used, !known.contains(&point.ssid))
    };
    best.sort_by(|a, b| {
        (rank(a), b.strength, named(&a.ssid)).cmp(&(rank(b), a.strength, named(&b.ssid)))
    });
    best.truncate(MOST);
    let line = |point: &Point| {
        let used = using == Some(point.ssid.as_slice());
        json!({
            "name": named(&point.ssid),
            "strength": f64::from(point.strength.min(100)) / 100.0,
            "security": point.lock.name(),
            "known": known.contains(&point.ssid),
            "joined": used && joined,
            "joining": used && !joined,
        })
    };
    best.into_iter().map(line).collect()
}

/// What the card is doing, in one word, from NetworkManager's number for it.
pub fn doing(on: bool, state: u32) -> &'static str {
    match state {
        _ if !on => "off",
        JOINED => "joined",
        PREPARING..JOINED => "joining",
        _ => "idle",
    }
}

/// Why something was not done, as the page's JavaScript catches it.
#[derive(Debug, PartialEq)]
pub struct Trouble {
    pub status: u32,
    pub name: &'static str,
    pub message: String,
}

pub(crate) fn trouble(status: u32, name: &'static str, message: impl Into<String>) -> Trouble {
    Trouble {
        status,
        name,
        message: message.into(),
    }
}

/// The page should ask the person for the password, or ask again.
const PASSWORD: &str = "PasswordError";

/// What a page asks to join: a network by name, with a password if it has one to give.
#[derive(Debug, PartialEq)]
pub struct Wish {
    pub name: String,
    pub password: Option<String>,
}

/// Reads { name, password }. `None` if the name is not one a network can have.
pub fn wish(input: &Value) -> Option<Wish> {
    let name = input["name"].as_str()?;
    let password = match &input["password"] {
        Value::Null => None,
        password => Some(password.as_str()?.to_owned()),
    };
    (1..=32).contains(&name.len()).then(|| Wish {
        name: name.to_owned(),
        password,
    })
}

/// How to join a network.
#[derive(Debug, PartialEq)]
pub enum Plan {
    /// As it was joined before, with what NetworkManager kept.
    Kept,
    /// Anew. With a password: how the key is agreed, and the password.
    Fresh(Option<(&'static str, String)>),
}

/// Decides how to join `name`, or says why it cannot be. `kept` is whether
/// NetworkManager has it saved.
pub fn plan(lock: Lock, password: Option<&str>, kept: bool, name: &str) -> Result<Plan, Trouble> {
    match (lock, password) {
        (Lock::Enterprise, _) => Err(trouble(
            400,
            "NotSupportedError",
            format!(
                "{name} asks each person for a name and a password. The desktop cannot join such a network yet."
            ),
        )),
        (Lock::Old, _) => Err(trouble(
            400,
            "NotSupportedError",
            format!("{name} uses WEP, which keeps nothing private. The desktop does not join it."),
        )),
        (Lock::Open, _) | (Lock::Password { .. }, None) if kept => Ok(Plan::Kept),
        (Lock::Open, _) => Ok(Plan::Fresh(None)),
        (Lock::Password { .. }, None) => {
            Err(trouble(400, PASSWORD, format!("{name} needs a password.")))
        }
        (Lock::Password { newest }, Some(password)) => {
            let hex = password.len() == 64 && password.bytes().all(|c| c.is_ascii_hexdigit());
            let fits = newest || hex || (8..=63).contains(&password.len());
            if password.is_empty() || !fits || password.chars().any(char::is_control) {
                let message = "A Wi-Fi password has 8 to 63 characters.";
                return Err(trouble(400, PASSWORD, message));
            }
            let agreed = if newest { "sae" } else { "wpa-psk" };
            Ok(Plan::Fresh(Some((agreed, password.to_owned()))))
        }
    }
}

/// Follows one attempt to join, and says when it has ended: joined, or
/// not, with NetworkManager's reason. NetworkManager names each attempt.
/// Only the one this desktop started counts, so another network coming or
/// going at the same moment is never taken for it.
#[derive(Default)]
pub struct Course {
    /// The attempt this desktop started, once NetworkManager has named it.
    mine: Option<String>,
    /// Every attempt that has ended, and whether it joined.
    ended: Vec<(String, bool)>,
    /// How often the card asked for the key.
    asked: u32,
    /// Why the card failed, as it said itself.
    failed: u32,
    /// Why the attempt ended, as NetworkManager said of the attempt.
    stopped: u32,
}

impl Course {
    /// The card moved to a new state, for a reason.
    pub fn card(&mut self, new: u32, reason: u32) {
        match new {
            // It looks for the key once, in what it keeps. Asked again, the key was wrong.
            NEEDS_KEY => self.asked += 1,
            FAILED => self.failed = reason,
            _ => {}
        }
    }

    /// An attempt moved to a new state: 2 is joined, 4 is over.
    pub fn attempt(&mut self, path: &str, state: u32, reason: u32) {
        if state == 2 || state == 4 {
            self.ended.push((path.to_owned(), state == 2));
        }
        if state == 4 && self.mine.as_deref().is_none_or(|mine| mine == path) {
            self.stopped = reason;
        }
    }

    /// NetworkManager named the attempt this desktop started.
    pub fn started(&mut self, path: &str) {
        self.mine = Some(path.to_owned());
    }

    /// Whether this desktop's attempt has ended, and if so whether it joined.
    pub fn over(&self) -> Option<bool> {
        let mine = self.mine.as_deref()?;
        let ended = self.ended.iter().find(|(path, _)| path == mine);
        ended.map(|(_, joined)| *joined)
    }

    /// Why it did not join, in the card's numbers.
    pub fn reason(&self) -> u32 {
        // The attempt's own reason 9 is that nobody gave the key.
        match (self.asked > 1 || self.stopped == 9, self.failed) {
            (true, _) => NO_KEY,
            (false, failed) => failed,
        }
    }
}

/// Words for why a network did not let this computer in. `typed` is
/// whether the person gave a password this time.
pub fn why(reason: u32, lock: Lock, typed: bool, name: &str) -> Trouble {
    let keyed = matches!(lock, Lock::Password { .. });
    match reason {
        // No key, or the network turned the key down.
        7..=11 if keyed && typed => trouble(
            403,
            PASSWORD,
            format!("{name} did not accept that password."),
        ),
        7..=11 if keyed => trouble(
            403,
            PASSWORD,
            format!("The saved password for {name} no longer works."),
        ),
        53 => trouble(404, "NotFoundError", format!("{name} is out of reach.")),
        5 | 15..=17 => trouble(
            502,
            "NetworkError",
            format!("{name} let this computer in but gave it no address."),
        ),
        _ => trouble(502, "NetworkError", format!("{name} could not be joined.")),
    }
}

fn none() -> Trouble {
    trouble(500, "NotReadableError", "This computer has no Wi-Fi.")
}

fn bus() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE).ok()
}

async fn call(
    bus: &gio::DBusConnection,
    path: &str,
    interface: &str,
    method: &str,
    input: Option<glib::Variant>,
) -> Result<glib::Variant, glib::Error> {
    let flags = gio::DBusCallFlags::NONE;
    bus.call_future(
        Some(NM),
        path,
        interface,
        method,
        input.as_ref(),
        None,
        flags,
        10_000,
    )
    .await
}

/// Everything one object says about itself under one interface.
async fn all(bus: &gio::DBusConnection, path: &str, interface: &str) -> Option<glib::VariantDict> {
    let reply = call(bus, path, PROPS, "GetAll", Some((interface,).to_variant())).await;
    Some(glib::VariantDict::new(Some(&reply.ok()?.child_value(0))))
}

fn number(about: &glib::VariantDict, key: &str) -> u32 {
    let value = about.lookup_value(key, None);
    value.and_then(|value| value.get::<u32>()).unwrap_or(0)
}

fn truth(about: &glib::VariantDict, key: &str) -> bool {
    let value = about.lookup_value(key, None);
    value.and_then(|value| value.get::<bool>()).unwrap_or(false)
}

/// The path under a key, unless it is "/", which is how nothing is written.
fn path(about: &glib::VariantDict, key: &str) -> Option<String> {
    let value = about.lookup_value(key, None)?;
    Some(value.str()?.to_owned()).filter(|path| path != "/")
}

fn paths(list: &glib::Variant) -> Vec<String> {
    let each = list.iter().filter_map(|path| path.str().map(str::to_owned));
    each.collect()
}

fn object(path: &str) -> glib::Variant {
    let path = glib::variant::ObjectPath::try_from(path.to_owned());
    path.map(|path| path.to_variant())
        .unwrap_or_else(|_| "/".to_variant())
}

/// The Wi-Fi card: what NetworkManager says of itself, the card's path and
/// what it says of the card. `None` with no NetworkManager or no card.
async fn card(bus: &gio::DBusConnection) -> Option<(glib::VariantDict, String, glib::VariantDict)> {
    let manager = all(bus, ROOT, NM).await?;
    let wanted = std::env::var(WHICH).ok();
    for device in paths(&manager.lookup_value("Devices", None)?) {
        let Some(about) = all(bus, &device, DEVICE).await else {
            continue;
        };
        let named = about.lookup_value("Interface", None);
        let named = named.and_then(|name| name.str().map(str::to_owned));
        if number(&about, "DeviceType") == WIFI && (wanted.is_none() || wanted == named) {
            return Some((manager, device, about));
        }
    }
    None
}

/// The access points the card hears.
async fn points(bus: &gio::DBusConnection, device: &str) -> Vec<Point> {
    let listed = call(bus, device, RADIO, "GetAllAccessPoints", None).await;
    let mut points = Vec::new();
    for path in listed
        .map(|listed| paths(&listed.child_value(0)))
        .unwrap_or_default()
    {
        if let Some(point) = point(bus, &path).await {
            points.push(point);
        }
    }
    points
}

async fn point(bus: &gio::DBusConnection, path: &str) -> Option<Point> {
    let about = all(bus, path, POINT).await?;
    let ssid = about.lookup_value("Ssid", None)?.get::<Vec<u8>>()?;
    let strength = about.lookup_value("Strength", None)?.get::<u8>()?;
    let flags = ["Flags", "WpaFlags", "RsnFlags"].map(|key| number(&about, key));
    Some(Point {
        path: path.to_owned(),
        ssid,
        strength,
        lock: lock(flags[0], flags[1], flags[2]),
    })
}

/// The Wi-Fi networks NetworkManager has saved: where each is kept, and its name.
type Saved = Vec<(String, Vec<u8>)>;

async fn saved(bus: &gio::DBusConnection) -> Saved {
    let listed = call(bus, SAVED, SAVING, "ListConnections", None).await;
    let mut saved = Vec::new();
    for path in listed
        .map(|listed| paths(&listed.child_value(0)))
        .unwrap_or_default()
    {
        let Ok(kept) = call(bus, &path, KEPT, "GetSettings", None).await else {
            continue;
        };
        let kept = kept.child_value(0);
        let part = |name: &str| {
            let found = kept
                .iter()
                .find(|part| part.child_value(0).str() == Some(name));
            found.map(|part| glib::VariantDict::new(Some(&part.child_value(1))))
        };
        let Some(wifi) = part("802-11-wireless") else {
            continue;
        };
        // A network this computer offers to others is not one it joins.
        let mode = wifi.lookup_value("mode", None);
        let joins = mode.is_none_or(|mode| mode.str() == Some("infrastructure"));
        let ssid = wifi.lookup_value("ssid", None).filter(|_| joins);
        if let Some(ssid) = ssid.and_then(|ssid| ssid.get::<Vec<u8>>()) {
            saved.push((path, ssid));
        }
    }
    saved
}

/// Wi-Fi now: { on, blocked, state, name, networks, known }. `kept` is the
/// saved networks if they were read before and have not changed since.
async fn read(bus: &gio::DBusConnection, kept: &RefCell<Option<Saved>>) -> Option<Value> {
    let (manager, device, about) = card(bus).await?;
    let on = truth(&manager, "WirelessEnabled");
    let state = number(&about, "State");
    let radio = all(bus, &device, RADIO).await?;
    let known = kept.borrow().clone();
    let known = match known {
        Some(known) => known,
        None => saved(bus).await,
    };
    kept.replace(Some(known.clone()));
    let points = if on {
        points(bus, &device).await
    } else {
        Vec::new()
    };
    // While it joins, the card has not settled on an access point yet, and
    // the network is named by what is being started.
    let using = match path(&radio, "ActiveAccessPoint") {
        Some(at) => points
            .iter()
            .find(|point| point.path == at)
            .map(|point| point.ssid.clone()),
        None => None,
    };
    let using = match (using, path(&about, "ActiveConnection")) {
        (Some(using), _) => Some(using),
        (None, Some(active)) if state >= PREPARING => {
            let active = all(bus, &active, ACTIVE).await;
            let kept = active.and_then(|active| path(&active, "Connection"));
            kept.and_then(|kept| {
                known
                    .iter()
                    .find(|(path, _)| *path == kept)
                    .map(|(_, ssid)| ssid.clone())
            })
        }
        _ => None,
    };
    let using = using.filter(|_| (PREPARING..=JOINED).contains(&state));
    let names: HashSet<Vec<u8>> = known.iter().map(|(_, ssid)| ssid.clone()).collect();
    let mut remembered: Vec<String> = names.iter().map(|ssid| named(ssid)).collect();
    remembered.sort_by_key(|name| name.to_lowercase());
    Some(json!({
        "on": on,
        "blocked": !truth(&manager, "WirelessHardwareEnabled"),
        "state": doing(on, state),
        "name": using.as_deref().map(named),
        "networks": nearby(&points, &names, using.as_deref(), state == JOINED),
        "known": remembered,
    }))
}

/// Wi-Fi now, read once. `None` when this computer has no Wi-Fi.
pub async fn now() -> Option<Value> {
    read(&bus()?, &RefCell::new(None)).await
}

/// What a listener keeps between readings.
struct Follow {
    bus: gio::DBusConnection,
    changed: Box<dyn Fn(Option<Value>)>,
    /// A reading is under way.
    busy: Cell<bool>,
    /// Something changed while it was, so another must follow.
    again: Cell<bool>,
    /// A reading is waiting for changes to settle.
    settling: Cell<bool>,
    /// The saved networks, until one is added, changed or removed.
    kept: RefCell<Option<Saved>>,
    /// Nobody listens any more.
    over: Cell<bool>,
}

fn look(follow: &Rc<Follow>) {
    if follow.busy.replace(true) {
        return follow.again.set(true);
    }
    let follow = follow.clone();
    glib::spawn_future_local(async move {
        loop {
            follow.again.set(false);
            let wifi = read(&follow.bus, &follow.kept).await;
            if follow.over.get() {
                return;
            }
            (follow.changed)(wifi);
            if !follow.again.get() {
                break;
            }
        }
        follow.busy.set(false);
    });
}

/// Reads once changes have stopped coming for a moment. A busy place sends
/// a change for every access point whose strength moves.
fn soon(follow: &Rc<Follow>) {
    if follow.settling.replace(true) {
        return;
    }
    let follow = follow.clone();
    glib::timeout_add_local_once(SETTLE, move || {
        follow.settling.set(false);
        if !follow.over.get() {
            look(&follow);
        }
    });
}

/// Listening for changes to Wi-Fi. It stops when this is let go.
pub struct Following {
    follow: Option<Rc<Follow>>,
    _heard: Vec<gio::SignalSubscription>,
}

impl Drop for Following {
    fn drop(&mut self) {
        if let Some(follow) = &self.follow {
            follow.over.set(true);
        }
    }
}

/// Calls `changed` with Wi-Fi now, and again whenever it may have changed,
/// until what it returns is let go. It hears `None` while there is no
/// NetworkManager or no card.
pub fn follow(changed: impl Fn(Option<Value>) + 'static) -> Following {
    let Some(bus) = bus() else {
        changed(None);
        return Following {
            follow: None,
            _heard: Vec::new(),
        };
    };
    let follow = Rc::new(Follow {
        bus: bus.clone(),
        changed: Box::new(changed),
        busy: Cell::new(false),
        again: Cell::new(false),
        settling: Cell::new(false),
        kept: RefCell::new(None),
        over: Cell::new(false),
    });
    let none = gio::DBusSignalFlags::NONE;
    // Everything NetworkManager says: a network heard or lost, a strength,
    // the card's state, a network saved or forgotten.
    let said = bus.subscribe_to_signal(Some(NM), None, None, None, None, none, {
        let follow = follow.clone();
        move |signal| {
            if signal.interface_name.starts_with(SAVING) {
                follow.kept.take();
            }
            soon(&follow);
        }
    });
    // NetworkManager itself starting or stopping.
    let (dbus, at) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
    let lives = bus.subscribe_to_signal(
        Some(dbus),
        Some(dbus),
        Some("NameOwnerChanged"),
        Some(at),
        Some(NM),
        none,
        {
            let follow = follow.clone();
            move |_| {
                follow.kept.take();
                soon(&follow);
            }
        },
    );
    look(&follow);
    Following {
        follow: Some(follow),
        _heard: vec![said, lives],
    }
}

/// The bus and the card, for a change.
async fn reach() -> Result<(gio::DBusConnection, glib::VariantDict, String), Trouble> {
    let bus = bus().ok_or_else(none)?;
    let (manager, device, _) = card(&bus).await.ok_or_else(none)?;
    Ok((bus, manager, device))
}

/// What NetworkManager said when it would not, without its own prefix.
fn said(error: &glib::Error) -> String {
    let text = error.message();
    let text = text.rsplit_once(": ").map_or(text, |(_, text)| text);
    text.trim().trim_end_matches('.').to_owned()
}

fn refused(error: &glib::Error) -> Trouble {
    let message = format!("NetworkManager would not: {}.", said(error));
    trouble(502, "NetworkError", message)
}

/// Turns Wi-Fi on or off.
pub async fn set(on: bool) -> Result<(), Trouble> {
    let (bus, manager, _) = reach().await?;
    if on && !truth(&manager, "WirelessHardwareEnabled") {
        let message = "Wi-Fi is switched off on the computer itself.";
        return Err(trouble(409, "InvalidStateError", message));
    }
    let input = (NM, "WirelessEnabled", on.to_variant()).to_variant();
    let done = call(&bus, ROOT, PROPS, "Set", Some(input)).await;
    done.map(|_| ()).map_err(|error| refused(&error))
}

/// Asks the card to listen for networks again. NetworkManager refuses when
/// it has just listened, which is no trouble to anyone.
pub async fn scan() -> Result<(), Trouble> {
    let (bus, _, device) = reach().await?;
    let nothing = glib::VariantDict::new(None).end();
    let input = glib::Variant::tuple_from_iter([nothing]);
    let _ = call(&bus, &device, RADIO, "RequestScan", Some(input)).await;
    Ok(())
}

/// Leaves the network in use. The card joins nothing by itself afterwards,
/// until the person joins one or turns Wi-Fi off and on.
pub async fn leave() -> Result<(), Trouble> {
    let (bus, _, device) = reach().await?;
    let done = call(&bus, &device, DEVICE, "Disconnect", None).await;
    done.map(|_| ()).map_err(|error| refused(&error))
}

/// Forgets a saved network and its password. If it is the one in use,
/// NetworkManager leaves it.
pub async fn forget(name: &str) -> Result<(), Trouble> {
    let bus = bus().ok_or_else(none)?;
    let saved = saved(&bus).await;
    let mut kept = saved
        .iter()
        .filter(|(_, ssid)| named(ssid) == name)
        .peekable();
    if kept.peek().is_none() {
        let message = format!("{name} is not a saved network.");
        return Err(trouble(404, "NotFoundError", message));
    }
    for (path, _) in kept {
        let done = call(&bus, path, KEPT, "Delete", None).await;
        done.map_err(|error| refused(&error))?;
    }
    Ok(())
}

/// Joins a network in range, and waits until it has let this computer in
/// or has not. A network joined before needs no password. One that was not
/// joined is not kept, so a wrong password leaves nothing behind.
pub async fn join(wish: &Wish) -> Result<(), Trouble> {
    let (bus, manager, device) = reach().await?;
    let name = wish.name.as_str();
    if !truth(&manager, "WirelessEnabled") {
        return Err(trouble(409, "InvalidStateError", "Wi-Fi is off."));
    }
    let heard = points(&bus, &device).await;
    let strongest = heard.iter().filter(|point| named(&point.ssid) == name);
    let Some(point) = strongest.max_by_key(|point| point.strength) else {
        let message = format!("{name} is not in range.");
        return Err(trouble(404, "NotFoundError", message));
    };
    let saved = saved(&bus).await;
    let kept: Vec<&String> = saved
        .iter()
        .filter(|(_, ssid)| *ssid == point.ssid)
        .map(|(path, _)| path)
        .collect();
    let typed = wish.password.is_some();
    let plan = plan(point.lock, wish.password.as_deref(), !kept.is_empty(), name)?;

    // The card and the attempt say how far it has come. Listening starts before the asking.
    let (tell, told) = oneshot::channel();
    let course = Rc::new(RefCell::new((Course::default(), Some(tell))));
    let settle = |course: &RefCell<(Course, Option<oneshot::Sender<bool>>)>| {
        let (course, tell) = &mut *course.borrow_mut();
        if let Some(joined) = course.over()
            && let Some(tell) = tell.take()
        {
            let _ = tell.send(joined);
        }
    };
    let none = gio::DBusSignalFlags::NONE;
    let step = |signal: &gio::DBusSignalRef, at: usize| {
        let step = signal.parameters.child_value(at);
        step.get::<u32>().unwrap_or(0)
    };
    let changed = Some("StateChanged");
    let card = bus.subscribe_to_signal(
        Some(NM),
        Some(DEVICE),
        changed,
        Some(&device),
        None,
        none,
        {
            let course = course.clone();
            move |signal| {
                course
                    .borrow_mut()
                    .0
                    .card(step(&signal, 0), step(&signal, 2))
            }
        },
    );
    let attempts = bus.subscribe_to_signal(Some(NM), Some(ACTIVE), changed, None, None, none, {
        let course = course.clone();
        move |signal| {
            let (state, reason) = (step(&signal, 0), step(&signal, 1));
            course
                .borrow_mut()
                .0
                .attempt(signal.object_path, state, reason);
            settle(&course);
        }
    });
    let started = match &plan {
        Plan::Kept => {
            let input = glib::Variant::tuple_from_iter([
                object(kept[0]),
                object(&device),
                object(&point.path),
            ]);
            let began = call(&bus, ROOT, NM, "ActivateConnection", Some(input)).await;
            began.map(|began| (None, began.child_value(0)))
        }
        Plan::Fresh(key) => {
            // What was saved under this name gave way to what the person typed now.
            for old in &kept {
                let _ = call(&bus, old, KEPT, "Delete", None).await;
            }
            // NetworkManager fills in the rest from what the access point announces.
            let parts = key.iter().map(|(agreed, password)| {
                let lock = glib::VariantDict::new(None);
                lock.insert_value("key-mgmt", &agreed.to_variant());
                lock.insert_value("psk", &password.to_variant());
                let part = "802-11-wireless-security".to_variant();
                glib::Variant::from_dict_entry(&part, &lock.end())
            });
            let part = glib::VariantTy::new("{sa{sv}}").expect("expected a valid type");
            let settings = glib::Variant::array_from_iter_with_type(part, parts);
            let input =
                glib::Variant::tuple_from_iter([settings, object(&device), object(&point.path)]);
            let made = call(&bus, ROOT, NM, "AddAndActivateConnection", Some(input)).await;
            made.map(|made| {
                let kept = made.child_value(0).str().map(str::to_owned);
                (kept, made.child_value(1))
            })
        }
    };
    let (made, attempt) = match started {
        Ok(started) => started,
        Err(error) => return Err(refused(&error)),
    };
    course.borrow_mut().0.started(attempt.str().unwrap_or("/"));
    settle(&course);
    let ended = glib::future_with_timeout(PATIENCE, told).await;
    let failed = match ended {
        Ok(Ok(true)) => return Ok(()),
        Ok(_) => {
            // The card says why a moment after the attempt is over.
            glib::timeout_future(Duration::from_millis(150)).await;
            let reason = course.borrow().0.reason();
            why(reason, point.lock, typed, name)
        }
        Err(_) => trouble(504, "TimeoutError", format!("{name} did not answer.")),
    };
    drop((card, attempts));
    // A network that did not let this computer in is not kept.
    if let Some(made) = made {
        let _ = call(&bus, &made, KEPT, "Delete", None).await;
    }
    Err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(ssid: &str, strength: u8, lock: Lock) -> Point {
        Point {
            path: format!("/{ssid}/{strength}"),
            ssid: ssid.as_bytes().to_vec(),
            strength,
            lock,
        }
    }

    const KEYED: Lock = Lock::Password { newest: false };

    #[test]
    fn reads_how_a_network_is_locked() {
        // WPA2 with one password, as the mini PC's own network announces it.
        assert_eq!(lock(3, 0, 392), KEYED);
        // WPA3 only, and WPA2 with WPA3.
        assert_eq!(lock(1, 0, 0x400 | 0x88), Lock::Password { newest: true });
        assert_eq!(lock(1, 0, 0x500 | 0x88), KEYED);
        // A name and a password for each person.
        assert_eq!(lock(1, 0, 0x200 | 0x88), Lock::Enterprise);
        assert_eq!(lock(0, 0, 0), Lock::Open);
        // Encrypted without a password is joined like an open network.
        assert_eq!(lock(1, 0, 0x800), Lock::Open);
        // Private with no keys offered is WEP.
        assert_eq!(lock(1, 0, 0), Lock::Old);
    }

    #[test]
    fn lists_each_name_once_with_the_one_in_use_first() {
        let points = [
            point("Cafe", 80, Lock::Open),
            point("Home", 40, KEYED),
            point("Home", 65, KEYED),
            point("Workshop", 90, KEYED),
            point("Garage", 30, KEYED),
            point("", 99, KEYED),
        ];
        let known = HashSet::from([b"Garage".to_vec(), b"Home".to_vec()]);
        let listed = nearby(&points, &known, Some(b"Home"), true);
        let names: Vec<&str> = listed
            .iter()
            .map(|line| line["name"].as_str().unwrap())
            .collect();
        // In use, then saved, then the rest by strength. A hidden network has no line.
        assert_eq!(names, ["Home", "Garage", "Workshop", "Cafe"]);
        assert_eq!(
            listed[0],
            json!({ "name": "Home", "strength": 0.65, "security": "password", "known": true, "joined": true, "joining": false })
        );
        assert_eq!(listed[3]["security"], "open");
        assert_eq!(listed[3]["known"], false);
        // While it joins, the line says so and not that it has.
        let joining = nearby(&points, &known, Some(b"Cafe"), false);
        assert_eq!(joining[0]["name"], "Cafe");
        assert_eq!(
            (&joining[0]["joined"], &joining[0]["joining"]),
            (&json!(false), &json!(true))
        );
        // A page never learns where an access point is.
        assert!(!listed.iter().any(|line| line.to_string().contains('/')));
    }

    #[test]
    fn tells_of_no_more_networks_than_its_limit() {
        let points: Vec<Point> = (0..60u8)
            .map(|n| point(&format!("Net {n}"), n, Lock::Open))
            .collect();
        let listed = nearby(&points, &HashSet::new(), None, false);
        assert_eq!(listed.len(), MOST);
        assert_eq!(listed[0]["name"], "Net 59");
    }

    #[test]
    fn says_what_the_card_is_doing() {
        assert_eq!(doing(false, 100), "off");
        assert_eq!(doing(true, 100), "joined");
        assert_eq!(doing(true, 50), "joining");
        assert_eq!(doing(true, 60), "joining");
        assert_eq!(doing(true, 30), "idle");
        assert_eq!(doing(true, 120), "idle");
    }

    #[test]
    fn takes_a_name_a_network_can_have() {
        assert_eq!(
            wish(&json!({ "name": "Home", "password": "secret-enough" })),
            Some(Wish {
                name: "Home".into(),
                password: Some("secret-enough".into())
            })
        );
        assert_eq!(wish(&json!({ "name": "Home" })).unwrap().password, None);
        assert_eq!(wish(&json!({ "name": "" })), None);
        assert_eq!(wish(&json!({ "name": "x".repeat(33) })), None);
        assert_eq!(wish(&json!({ "name": 7 })), None);
        assert_eq!(wish(&json!({ "name": "Home", "password": 7 })), None);
        assert_eq!(wish(&json!({})), None);
    }

    #[test]
    fn plans_how_to_join() {
        let fresh = |agreed, password: &str| Ok(Plan::Fresh(Some((agreed, password.to_owned()))));
        assert_eq!(plan(Lock::Open, None, false, "Cafe"), Ok(Plan::Fresh(None)));
        assert_eq!(plan(Lock::Open, None, true, "Cafe"), Ok(Plan::Kept));
        assert_eq!(plan(KEYED, None, true, "Home"), Ok(Plan::Kept));
        assert_eq!(
            plan(KEYED, Some("12345678"), false, "Home"),
            fresh("wpa-psk", "12345678")
        );
        // A password typed now is used even where one was saved.
        assert_eq!(
            plan(KEYED, Some("12345678"), true, "Home"),
            fresh("wpa-psk", "12345678")
        );
        assert_eq!(
            plan(Lock::Password { newest: true }, Some("short"), false, "New"),
            fresh("sae", "short")
        );
        let asks = |plan: Result<Plan, Trouble>| plan.unwrap_err().name;
        assert_eq!(asks(plan(KEYED, None, false, "Home")), PASSWORD);
        assert_eq!(asks(plan(KEYED, Some("short"), false, "Home")), PASSWORD);
        assert_eq!(
            asks(plan(KEYED, Some(&"x".repeat(64)), false, "Home")),
            PASSWORD
        );
        assert_eq!(asks(plan(KEYED, Some(""), true, "Home")), PASSWORD);
        assert!(plan(KEYED, Some(&"a1".repeat(32)), false, "Home").is_ok());
        assert_eq!(
            asks(plan(Lock::Enterprise, Some("12345678"), false, "Work")),
            "NotSupportedError"
        );
        assert_eq!(
            asks(plan(Lock::Old, Some("12345"), true, "Attic")),
            "NotSupportedError"
        );
    }

    #[test]
    fn follows_its_own_attempt_until_it_has_joined_or_not() {
        let (mine, other) = ("/attempt/7", "/attempt/6");
        // Joined: the card asks for the key once, which is how it looks in what it keeps.
        let mut course = Course::default();
        course.attempt(other, 4, 2);
        for (new, reason) in [
            (110, 0),
            (30, 0),
            (40, 0),
            (50, 0),
            (60, 0),
            (50, 0),
            (100, 0),
        ] {
            course.card(new, reason);
        }
        // Until NetworkManager names the attempt, nothing that ends is taken for it.
        assert_eq!(course.over(), None);
        course.started(mine);
        assert_eq!(course.over(), None);
        course.attempt(mine, 1, 0);
        assert_eq!(course.over(), None);
        course.attempt(mine, 2, 0);
        assert_eq!(course.over(), Some(true));

        // An attempt that ended before its name was known still counts.
        let mut course = Course::default();
        course.attempt(mine, 4, 3);
        course.started(mine);
        assert_eq!(course.over(), Some(false));

        // Asked for the key a second time: it was wrong, as the mini PC's test network showed.
        let mut course = Course::default();
        course.started(mine);
        for (new, reason) in [
            (40, 0),
            (50, 0),
            (60, 0),
            (40, 0),
            (50, 0),
            (60, 8),
            (120, 7),
        ] {
            course.card(new, reason);
        }
        course.attempt(mine, 4, 9);
        assert_eq!((course.over(), course.reason()), (Some(false), NO_KEY));

        // The card's own reason is kept when the key was not the trouble.
        let mut course = Course::default();
        course.started(mine);
        course.card(120, 53);
        course.attempt(mine, 4, 3);
        assert_eq!((course.over(), course.reason()), (Some(false), 53));

        // Another network going down at the same moment is not this one failing.
        let mut course = Course::default();
        course.started(mine);
        course.attempt(other, 4, 2);
        assert_eq!(course.over(), None);
    }

    #[test]
    fn says_why_a_network_did_not_let_it_in() {
        let said = |reason, lock, typed| {
            let trouble = why(reason, lock, typed, "Home");
            (trouble.name, trouble.message)
        };
        assert_eq!(
            said(7, KEYED, true),
            (PASSWORD, "Home did not accept that password.".into())
        );
        assert_eq!(
            said(8, KEYED, false),
            (
                PASSWORD,
                "The saved password for Home no longer works.".into()
            )
        );
        assert_eq!(said(7, Lock::Open, false).0, "NetworkError");
        assert_eq!(
            said(53, KEYED, true),
            ("NotFoundError", "Home is out of reach.".into())
        );
        assert_eq!(said(16, KEYED, true).0, "NetworkError");
        assert_eq!(said(1, KEYED, true).1, "Home could not be joined.");
    }

    #[test]
    fn shows_a_name_that_is_not_text() {
        assert_eq!(named(b"Home"), "Home");
        assert_eq!(named(&[0xff, b'a']), "\u{fffd}a");
    }
}
