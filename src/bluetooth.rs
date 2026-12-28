//! Bluetooth. BlueZ finds the devices, pairs with them and keeps their
//! keys. The desktop asks it over the system bus and hears of every change
//! from its signals. A page is told what each device is called, what kind
//! of thing it is and how well it is heard. It is never told a device's
//! address: each device has a short name of the desktop's own instead,
//! which means nothing outside this process.
use crate::wifi::{Trouble, trouble};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

const BLUEZ: &str = "org.bluez";
const OBJECTS: &str = "org.freedesktop.DBus.ObjectManager";
const PROPS: &str = "org.freedesktop.DBus.Properties";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENTS: &str = "org.bluez.AgentManager1";
const AGENT: &str = "org.bluez.Agent1";
/// Where this process answers BlueZ's questions about a pairing.
const ASKED: &str = "/dev/colibrium/bluetooth";
const REJECTED: &str = "org.bluez.Error.Rejected";

/// Names the radio to use on a computer with more than one, as BlueZ
/// names it: hci0, hci1. Without it the first is used.
const WHICH: &str = "CLBR_BLUETOOTH_ADAPTER";

/// The most devices a page is told of.
const MOST: usize = 40;
/// How long a change is waited on before the devices are read again. A
/// search sends a change each time a device is heard.
const SETTLE: Duration = Duration::from_millis(250);
/// How long one search for devices lasts.
const SEARCH: Duration = Duration::from_secs(30);
/// How long a pairing may take, in milliseconds: the person may have a
/// code to type on the device.
const PAIRING: i32 = 90_000;
/// How long a device may take to connect, in milliseconds.
const CONNECTING: i32 = 35_000;

/// What the desktop can do in a pairing: show a code, and take a yes or a no.
const CAN: &str = "DisplayYesNo";

const DESCRIBED: &str = r#"<node><interface name="org.bluez.Agent1">
  <method name="Release"/>
  <method name="RequestPinCode"><arg type="o" direction="in"/><arg type="s" direction="out"/></method>
  <method name="DisplayPinCode"><arg type="o" direction="in"/><arg type="s" direction="in"/></method>
  <method name="RequestPasskey"><arg type="o" direction="in"/><arg type="u" direction="out"/></method>
  <method name="DisplayPasskey"><arg type="o" direction="in"/><arg type="u" direction="in"/><arg type="q" direction="in"/></method>
  <method name="RequestConfirmation"><arg type="o" direction="in"/><arg type="u" direction="in"/></method>
  <method name="RequestAuthorization"><arg type="o" direction="in"/></method>
  <method name="AuthorizeService"><arg type="o" direction="in"/><arg type="s" direction="in"/></method>
  <method name="Cancel"/>
</interface></node>"#;

/// One device BlueZ knows of: paired before, or heard in a search.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub path: String,
    /// What it calls itself, or what the person called it. `None` for one
    /// that has not said.
    pub name: Option<String>,
    /// BlueZ's word for what it is: audio-headset, input-keyboard, phone.
    pub icon: String,
    pub paired: bool,
    pub connected: bool,
    /// How well it was heard in the search under way, in dBm.
    pub heard: Option<i16>,
    /// Its battery, from 0 to 100, if it says.
    pub battery: Option<u8>,
}

/// What kind of thing a device is, in one word a page can pick a picture by.
pub fn kind(icon: &str) -> &'static str {
    match icon {
        "audio-headset" | "audio-headphones" | "audio-card" | "audio-speakers" => "audio",
        "input-keyboard" => "keyboard",
        "input-mouse" | "input-tablet" => "mouse",
        "input-gaming" => "gamepad",
        "phone" | "modem" => "phone",
        "computer" => "computer",
        "video-display" | "multimedia-player" | "camera-video" | "camera-photo" => "screen",
        "printer" | "scanner" => "printer",
        _ => "other",
    }
}

/// How well a device is heard, from 0 to 1. Right beside the computer it
/// is about -35 dBm, and at the edge of reach about -95.
pub fn strength(heard: i16) -> f64 {
    let level = (f64::from(heard) + 95.0) / 60.0;
    (level.clamp(0.0, 1.0) * 100.0).round() / 100.0
}

/// What a device is called when its own name is its address, which is how
/// BlueZ names one that has not said. A page is never shown an address.
pub fn called(alias: Option<&str>, name: Option<&str>, address: &str) -> Option<String> {
    let spelled = address.replace(':', "-");
    let alias = alias.filter(|alias| !alias.is_empty() && *alias != spelled && *alias != address);
    alias.or(name).map(str::to_owned)
}

/// The devices as a page is told of them: the connected ones first, then
/// the paired ones by name, then the ones a search heard, nearest first. A
/// device heard with no name is left out: a busy place is full of them and
/// nobody could tell one from another. `id` gives the desktop's own name
/// for a device.
pub fn shown(devices: &[Device], mut id: impl FnMut(&str) -> String) -> Vec<Value> {
    let mut listed: Vec<&Device> = devices
        .iter()
        .filter(|device| device.paired || device.connected || device.name.is_some())
        .collect();
    let label = |device: &Device| device.name.clone().unwrap_or_default().to_lowercase();
    listed.sort_by(|a, b| {
        let rank = |device: &Device| (!device.connected, !device.paired);
        let near = |device: &Device| match device.paired {
            true => 0,
            false => -i32::from(device.heard.unwrap_or(i16::MIN)),
        };
        (rank(a), near(a), label(a), &a.path).cmp(&(rank(b), near(b), label(b), &b.path))
    });
    listed.truncate(MOST);
    let line = |device: &Device| {
        json!({
            "id": id(&device.path),
            "name": device.name.as_deref().unwrap_or("Unnamed device"),
            "kind": kind(&device.icon),
            "paired": device.paired,
            "connected": device.connected,
            "battery": device.battery.map(|level| f64::from(level.min(100)) / 100.0),
            "strength": device.heard.map(strength),
        })
    };
    listed.into_iter().map(line).collect()
}

/// Splits what GDBus says of an error into BlueZ's name for it and its
/// words: "GDBus.Error:org.bluez.Error.Failed: br-connection-page-timeout".
pub fn parts(message: &str) -> (&str, &str) {
    let Some(rest) = message.strip_prefix("GDBus.Error:") else {
        return ("", message.trim());
    };
    let (name, words) = rest.split_once(": ").unwrap_or((rest, ""));
    (name.trim(), words.trim())
}

/// Words for why a device was not paired or connected, from BlueZ's name
/// for the error and what it said. `pairing` is whether it was being paired.
pub fn why(error: &str, words: &str, pairing: bool, name: &str) -> Trouble {
    let lower = words.to_lowercase();
    let has = |part: &str| lower.contains(part);
    let short = error.rsplit('.').next().unwrap_or(error);
    let silent = format!("{name} did not answer. It may be off, asleep or out of reach.");
    match short {
        "AuthenticationCanceled" => trouble(
            409,
            "AbortError",
            format!("Pairing with {name} was stopped."),
        ),
        "AuthenticationRejected" => {
            trouble(403, "AbortError", format!("{name} said no to pairing."))
        }
        "AuthenticationFailed" => trouble(
            403,
            "SecurityError",
            format!(
                "{name} and this computer did not agree. Put it in pairing mode and try again."
            ),
        ),
        "AuthenticationTimeout" | "NoReply" | "TimedOut" => trouble(
            504,
            "TimeoutError",
            match pairing {
                true => format!("{name} did not finish pairing in time."),
                false => format!("{name} did not answer in time."),
            },
        ),
        "ConnectionAttemptFailed" => trouble(404, "NotFoundError", silent),
        "NotReady" => trouble(409, "InvalidStateError", "Bluetooth is off."),
        "InProgress" => trouble(
            409,
            "InvalidStateError",
            format!("{name} is already being connected."),
        ),
        "DoesNotExist" | "UnknownObject" | "UnknownMethod" => trouble(
            404,
            "NotFoundError",
            format!("{name} is not known any more. Search for it again."),
        ),
        "NotAvailable" | "NotSupported" => trouble(
            400,
            "NotSupportedError",
            format!("{name} offers nothing this computer can use."),
        ),
        _ if has("profile-unavailable") || has("no more profiles") => trouble(
            400,
            "NotSupportedError",
            format!("{name} offers nothing this computer can use."),
        ),
        _ if has("page-timeout") || has("host is down") || has("abort-by-local") => {
            trouble(404, "NotFoundError", silent)
        }
        _ if has("connection-refused") => {
            trouble(403, "AbortError", format!("{name} refused the connection."))
        }
        _ if has("canceled") || has("cancelled") => {
            trouble(409, "AbortError", format!("Connecting {name} was stopped."))
        }
        _ => {
            let did = if pairing { "paired" } else { "connected" };
            let said = match words.trim_end_matches('.') {
                "" => String::new(),
                said => format!(" BlueZ says: {said}."),
            };
            trouble(
                502,
                "NetworkError",
                format!("{name} could not be {did}.{said}"),
            )
        }
    }
}

/// What BlueZ asks the person while a device is paired.
struct Question {
    /// The device it is about.
    device: String,
    /// The six digits to compare, or to type on the device.
    code: String,
    /// BlueZ waits for a yes or a no. Without it the code is typed on the
    /// device, and BlueZ hears the answer from there.
    waits: Option<gio::DBusMethodInvocation>,
}

/// What this process keeps about Bluetooth between calls.
#[derive(Default)]
struct Kept {
    /// The devices pages were told of. A device's place here is its name to a page.
    told: Vec<String>,
    /// Whether BlueZ's questions are answered at `ASKED` yet.
    answering: bool,
    /// Who BlueZ is on the bus. Nobody else may ask.
    daemon: Option<String>,
    /// The device being paired for a page. Questions about any other are refused.
    pairing: Option<String>,
    question: Option<Question>,
    /// The person said no to the code, so the pairing ends by their own choice.
    declined: bool,
    /// Everyone who is told when the question changes.
    listeners: Vec<Weak<Follow>>,
    /// Counts searches, so that only the last one's end stops the search.
    searches: u32,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

/// The desktop's own name for a device, made the first time it is told of.
fn id(path: &str) -> String {
    KEPT.with_borrow_mut(|kept| {
        let at = kept.told.iter().position(|told| told == path);
        let at = at.unwrap_or_else(|| {
            kept.told.push(path.to_owned());
            kept.told.len() - 1
        });
        format!("d{}", at + 1)
    })
}

/// The device a page means by `id`.
fn meant(id: &str) -> Option<String> {
    let at: usize = id.strip_prefix('d')?.parse().ok()?;
    KEPT.with_borrow(|kept| kept.told.get(at.checked_sub(1)?).cloned())
}

fn none() -> Trouble {
    trouble(500, "NotReadableError", "This computer has no Bluetooth.")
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
    patience: i32,
) -> Result<glib::Variant, glib::Error> {
    let flags = gio::DBusCallFlags::NONE;
    bus.call_future(
        Some(BLUEZ),
        path,
        interface,
        method,
        input.as_ref(),
        None,
        flags,
        patience,
    )
    .await
}

fn truth(about: &glib::VariantDict, key: &str) -> bool {
    let value = about.lookup_value(key, None);
    value.and_then(|value| value.get::<bool>()).unwrap_or(false)
}

fn text(about: &glib::VariantDict, key: &str) -> Option<String> {
    let value = about.lookup_value(key, None)?;
    value.str().map(str::to_owned)
}

fn object(path: &str) -> glib::Variant {
    let path = glib::variant::ObjectPath::try_from(path.to_owned());
    path.map(|path| path.to_variant())
        .unwrap_or_else(|_| "/".to_variant())
}

/// The computer's own Bluetooth radio.
struct Radio {
    path: String,
    on: bool,
    /// Switched off by a key on the computer, or by another program for all radios.
    blocked: bool,
    searching: bool,
    /// What other devices see this computer called.
    name: String,
}

/// The radio and the devices it knows. `None` with no BlueZ or no radio.
async fn objects(bus: &gio::DBusConnection) -> Option<(Radio, Vec<Device>)> {
    let listed = call(bus, "/", OBJECTS, "GetManagedObjects", None, 10_000).await;
    let listed = listed.ok()?.child_value(0);
    let (mut radios, mut devices) = (Vec::new(), Vec::new());
    for entry in listed.iter() {
        let Some(path) = entry.child_value(0).str().map(str::to_owned) else {
            continue;
        };
        let faces = entry.child_value(1);
        let face = |name: &str| {
            let found = faces
                .iter()
                .find(|face| face.child_value(0).str() == Some(name));
            found.map(|face| glib::VariantDict::new(Some(&face.child_value(1))))
        };
        if let Some(about) = face(ADAPTER) {
            let state = text(&about, "PowerState");
            radios.push(Radio {
                on: truth(&about, "Powered"),
                blocked: state.is_some_and(|state| state.ends_with("blocked")),
                searching: truth(&about, "Discovering"),
                name: text(&about, "Alias").unwrap_or_default(),
                path,
            });
        } else if let Some(about) = face(DEVICE) {
            let heard = about.lookup_value("RSSI", None);
            let battery = face(BATTERY).and_then(|about| about.lookup_value("Percentage", None));
            let address = text(&about, "Address").unwrap_or_default();
            let (alias, name) = (text(&about, "Alias"), text(&about, "Name"));
            devices.push((
                text(&about, "Adapter").unwrap_or_default(),
                Device {
                    name: called(alias.as_deref(), name.as_deref(), &address),
                    icon: text(&about, "Icon").unwrap_or_default(),
                    paired: truth(&about, "Paired"),
                    connected: truth(&about, "Connected"),
                    heard: heard.and_then(|heard| heard.get::<i16>()),
                    battery: battery.and_then(|level| level.get::<u8>()),
                    path,
                },
            ));
        }
    }
    radios.sort_by(|a, b| a.path.cmp(&b.path));
    let wanted = std::env::var(WHICH).ok();
    let wanted = wanted.map(|wanted| format!("/{wanted}"));
    let radio = radios.into_iter().find(|radio| {
        let named = wanted.as_ref();
        named.is_none_or(|wanted| radio.path.ends_with(wanted.as_str()))
    })?;
    let devices = devices.into_iter();
    let devices = devices.filter(|(of, _)| *of == radio.path);
    let devices = devices.map(|(_, device)| device).collect();
    Some((radio, devices))
}

/// Bluetooth now: { on, blocked, searching, name, devices, pairing }.
async fn read(bus: &gio::DBusConnection) -> Option<Value> {
    let (radio, devices) = objects(bus).await?;
    let pairing = KEPT.with_borrow(|kept| {
        let question = kept.question.as_ref()?;
        let device = devices.iter().find(|device| device.path == question.device);
        let name = device.and_then(|device| device.name.clone());
        Some((
            question.device.clone(),
            name.unwrap_or_else(|| "Unnamed device".to_owned()),
            question.code.clone(),
            if question.waits.is_some() {
                "confirm"
            } else {
                "type"
            },
        ))
    });
    let pairing = pairing.map(|(device, name, code, how)| {
        json!({ "id": id(&device), "name": name, "code": code, "how": how })
    });
    Some(json!({
        "on": radio.on,
        "blocked": radio.blocked,
        "searching": radio.searching,
        "name": radio.name,
        "devices": if radio.on { shown(&devices, id) } else { Vec::new() },
        "pairing": pairing,
    }))
}

/// Bluetooth now, read once. `None` when this computer has no Bluetooth.
pub async fn now() -> Option<Value> {
    read(&bus()?).await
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
    /// Nobody listens any more.
    over: Cell<bool>,
}

fn look(follow: &Rc<Follow>) {
    if follow.over.get() {
        return;
    }
    if follow.busy.replace(true) {
        return follow.again.set(true);
    }
    let follow = follow.clone();
    glib::spawn_future_local(async move {
        loop {
            follow.again.set(false);
            let bluetooth = read(&follow.bus).await;
            if follow.over.get() {
                return;
            }
            (follow.changed)(bluetooth);
            if !follow.again.get() {
                break;
            }
        }
        follow.busy.set(false);
    });
}

/// Reads once changes have stopped coming for a moment.
fn soon(follow: &Rc<Follow>) {
    if follow.settling.replace(true) {
        return;
    }
    let follow = follow.clone();
    glib::timeout_add_local_once(SETTLE, move || {
        follow.settling.set(false);
        look(&follow);
    });
}

/// Tells every listener at once: the question of a pairing came or went.
fn tell() {
    let listeners: Vec<Rc<Follow>> = KEPT.with_borrow_mut(|kept| {
        kept.listeners.retain(|follow| follow.strong_count() > 0);
        kept.listeners.iter().filter_map(Weak::upgrade).collect()
    });
    listeners.iter().for_each(look);
}

/// Listening for changes to Bluetooth. It stops when this is let go.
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

/// Calls `changed` with Bluetooth now, and again whenever it may have
/// changed, until what it returns is let go. It hears `None` while there
/// is no BlueZ or no radio.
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
        over: Cell::new(false),
    });
    let none = gio::DBusSignalFlags::NONE;
    // Everything BlueZ says: a device heard or gone, paired, connected, the radio on or off.
    let said = bus.subscribe_to_signal(Some(BLUEZ), None, None, None, None, none, {
        let follow = follow.clone();
        move |_| soon(&follow)
    });
    // BlueZ itself starting or stopping.
    let (dbus, at) = ("org.freedesktop.DBus", "/org/freedesktop/DBus");
    let lives = bus.subscribe_to_signal(
        Some(dbus),
        Some(dbus),
        Some("NameOwnerChanged"),
        Some(at),
        Some(BLUEZ),
        none,
        {
            let follow = follow.clone();
            move |_| soon(&follow)
        },
    );
    KEPT.with_borrow_mut(|kept| kept.listeners.push(Rc::downgrade(&follow)));
    look(&follow);
    Following {
        follow: Some(follow),
        _heard: vec![said, lives],
    }
}

/// The bus, the radio and its devices, for a change.
async fn reach() -> Result<(gio::DBusConnection, Radio, Vec<Device>), Trouble> {
    let bus = bus().ok_or_else(none)?;
    let (radio, devices) = objects(&bus).await.ok_or_else(none)?;
    Ok((bus, radio, devices))
}

/// The device a page means, as BlueZ knows it now.
fn find(devices: &[Device], id: &str) -> Result<Device, Trouble> {
    let path = meant(id);
    let device = path.and_then(|path| devices.iter().find(|device| device.path == path));
    device.cloned().ok_or_else(|| {
        let message = "That device is not known any more. Search for it again.";
        trouble(404, "NotFoundError", message)
    })
}

fn label(device: &Device) -> String {
    let name = device.name.clone();
    name.unwrap_or_else(|| "The device".to_owned())
}

/// Words for an error from BlueZ, or from the bus when BlueZ took too long.
fn explain(error: &glib::Error, pairing: bool, name: &str) -> Trouble {
    if error.matches(gio::IOErrorEnum::TimedOut) {
        return why("TimedOut", "", pairing, name);
    }
    let (kind, words) = parts(error.message());
    why(kind, words, pairing, name)
}

fn is(error: &glib::Error, kind: &str) -> bool {
    parts(error.message()).0.ends_with(kind)
}

/// Turns Bluetooth on or off.
pub async fn set(on: bool) -> Result<(), Trouble> {
    let (bus, radio, _) = reach().await?;
    if on && radio.blocked {
        let message = "Bluetooth is switched off on the computer itself.";
        return Err(trouble(409, "InvalidStateError", message));
    }
    let input = (ADAPTER, "Powered", on.to_variant()).to_variant();
    let done = call(&bus, &radio.path, PROPS, "Set", Some(input), 10_000).await;
    done.map(|_| ()).map_err(|error| {
        let (_, words) = parts(error.message());
        let message = format!("Bluetooth could not be turned {}. BlueZ says: {words}.", {
            if on { "on" } else { "off" }
        });
        trouble(502, "NetworkError", message)
    })
}

/// Searches for devices for half a minute. The devices watched change as
/// they are heard. Asked again meanwhile, the search goes on for another
/// half minute from then.
pub async fn search() -> Result<(), Trouble> {
    let (bus, radio, _) = reach().await?;
    if !radio.on {
        return Err(trouble(409, "InvalidStateError", "Bluetooth is off."));
    }
    let mine = KEPT.with_borrow_mut(|kept| {
        kept.searches += 1;
        kept.searches
    });
    match call(&bus, &radio.path, ADAPTER, "StartDiscovery", None, 10_000).await {
        Err(error) if !is(&error, "InProgress") => return Err(explain(&error, false, "Bluetooth")),
        _ => {}
    }
    glib::timeout_add_local_once(SEARCH, move || {
        if KEPT.with_borrow(|kept| kept.searches) != mine {
            return;
        }
        glib::spawn_future_local(async move {
            let _ = call(&bus, &radio.path, ADAPTER, "StopDiscovery", None, 10_000).await;
        });
    });
    Ok(())
}

/// Takes the question away, and tells BlueZ no if it still waits.
fn withdraw() {
    let question = KEPT.with_borrow_mut(|kept| kept.question.take());
    if let Some(waits) = question.and_then(|question| question.waits) {
        waits.return_dbus_error(REJECTED, "The pairing is over.");
    }
    tell();
}

/// BlueZ asks something about a pairing. Only the device this process is
/// pairing for a page is answered: a device that asks to pair by itself is
/// refused, since nobody at this computer asked for it.
fn asked(
    from: Option<&str>,
    method: &str,
    input: &glib::Variant,
    reply: gio::DBusMethodInvocation,
) {
    let (daemon, pairing) = KEPT.with_borrow(|kept| (kept.daemon.clone(), kept.pairing.clone()));
    if from.is_none() || from != daemon.as_deref() {
        return reply.return_dbus_error(REJECTED, "Only BlueZ may ask.");
    }
    let device = match input.n_children() {
        0 => None,
        _ => input.child_value(0).str().map(str::to_owned),
    };
    let ours = device.is_some() && device == pairing;
    let ask = |code: String, waits: Option<gio::DBusMethodInvocation>| {
        let device = device.clone().unwrap_or_default();
        let same = KEPT.with_borrow(|kept| {
            let question = kept.question.as_ref();
            question.is_some_and(|question| question.code == code && question.device == device)
        });
        // A code being typed is told of again at each key. Once is enough.
        if same && waits.is_none() {
            return;
        }
        let question = Question {
            device,
            code,
            waits,
        };
        let old = KEPT.with_borrow_mut(|kept| kept.question.replace(question));
        if let Some(waits) = old.and_then(|old| old.waits) {
            waits.return_dbus_error(REJECTED, "Asked again.");
        }
        tell();
    };
    let digits = || {
        let code = input.child_value(1).get::<u32>().unwrap_or(0);
        format!("{code:06}")
    };
    match method {
        "Release" | "Cancel" => {
            withdraw();
            reply.return_value(None);
        }
        "DisplayPinCode" if ours => {
            ask(input.child_value(1).str().unwrap_or("").to_owned(), None);
            reply.return_value(None);
        }
        "DisplayPasskey" if ours => {
            ask(digits(), None);
            reply.return_value(None);
        }
        "RequestConfirmation" if ours => ask(digits(), Some(reply)),
        // The person chose this device to pair. That is the yes these two ask for.
        "RequestAuthorization" | "AuthorizeService" if ours => reply.return_value(None),
        // A code shown on the device and typed here is not something the desktop can take yet.
        _ => reply.return_dbus_error(REJECTED, "The desktop does not answer this."),
    }
}

/// Has BlueZ put its questions about pairings this process starts to this
/// process. It is not made the one that answers for the whole computer, so
/// a device that asks to pair by itself is not this process's to answer.
async fn answering(bus: &gio::DBusConnection) -> Result<(), Trouble> {
    let failed = |words: &str| {
        let message = format!("The desktop could not answer for a pairing: {words}.");
        trouble(500, "NetworkError", message)
    };
    if !KEPT.with_borrow(|kept| kept.answering) {
        let node = gio::DBusNodeInfo::for_xml(DESCRIBED).expect("expected a valid interface");
        let interface = node
            .lookup_interface(AGENT)
            .expect("expected the interface just described");
        let served = bus
            .register_object(ASKED, &interface)
            .method_call(|_, from, _, _, method, input, reply| asked(from, method, &input, reply))
            .build();
        served.map_err(|error| failed(error.message()))?;
        KEPT.with_borrow_mut(|kept| kept.answering = true);
    }
    // BlueZ may have started again since, under another name and with nothing registered.
    let flags = gio::DBusCallFlags::NONE;
    let dbus = "org.freedesktop.DBus";
    let owner = bus.call_future(
        Some(dbus),
        "/org/freedesktop/DBus",
        dbus,
        "GetNameOwner",
        Some(&(BLUEZ,).to_variant()),
        None,
        flags,
        10_000,
    );
    let owner = owner.await.map_err(|error| failed(error.message()))?;
    let owner = owner.child_value(0).str().map(str::to_owned);
    KEPT.with_borrow_mut(|kept| kept.daemon = owner);
    let input = glib::Variant::tuple_from_iter([object(ASKED), CAN.to_variant()]);
    match call(
        bus,
        "/org/bluez",
        AGENTS,
        "RegisterAgent",
        Some(input),
        10_000,
    )
    .await
    {
        Err(error) if !is(&error, "AlreadyExists") => Err(failed(parts(error.message()).1)),
        _ => Ok(()),
    }
}

/// Connects a device, pairing with it first if it never was, and waits
/// until it is connected or is not. While it pairs, BlueZ may have a code
/// for the person: that is told to everyone who follows, and `answer`
/// gives the person's yes or no.
pub async fn connect(id: &str) -> Result<(), Trouble> {
    let (bus, radio, devices) = reach().await?;
    if !radio.on {
        return Err(trouble(409, "InvalidStateError", "Bluetooth is off."));
    }
    let device = find(&devices, id)?;
    let name = label(&device);
    if !device.paired {
        answering(&bus).await?;
        KEPT.with_borrow_mut(|kept| {
            kept.pairing = Some(device.path.clone());
            kept.declined = false;
        });
        let paired = call(&bus, &device.path, DEVICE, "Pair", None, PAIRING).await;
        let declined = KEPT.with_borrow_mut(|kept| {
            kept.pairing = None;
            std::mem::take(&mut kept.declined)
        });
        withdraw();
        if let Err(error) = paired
            && !is(&error, "AlreadyExists")
        {
            if error.matches(gio::IOErrorEnum::TimedOut) {
                let _ = call(&bus, &device.path, DEVICE, "CancelPairing", None, 10_000).await;
            }
            // A device that was not paired is not left connected.
            let _ = call(&bus, &device.path, DEVICE, "Disconnect", None, 10_000).await;
            // BlueZ calls the person's own no a failure. It was their choice.
            return Err(match declined {
                true => why("AuthenticationCanceled", "", true, &name),
                false => explain(&error, true, &name),
            });
        }
        // Trusted, it may come back by itself and use what it offers without a question.
        let input = (DEVICE, "Trusted", true.to_variant()).to_variant();
        let _ = call(&bus, &device.path, PROPS, "Set", Some(input), 10_000).await;
    }
    match call(&bus, &device.path, DEVICE, "Connect", None, CONNECTING).await {
        Err(error) if !is(&error, "AlreadyConnected") => Err(explain(&error, false, &name)),
        _ => Ok(()),
    }
}

/// Gives the person's answer to the question of the pairing under way:
/// yes, the code is the same on both, or no. A no also stops a pairing
/// whose code is being typed on the device.
pub async fn answer(yes: bool) -> Result<(), Trouble> {
    let question = KEPT.with_borrow_mut(|kept| match (&kept.question, yes) {
        // A code that is typed on the device needs no yes here.
        (Some(question), true) if question.waits.is_none() => None,
        _ => kept.question.take(),
    });
    let Some(question) = question else {
        let waiting = KEPT.with_borrow(|kept| kept.question.is_some());
        return match waiting {
            true => Ok(()),
            false => Err(trouble(409, "InvalidStateError", "Nothing is being asked.")),
        };
    };
    KEPT.with_borrow_mut(|kept| kept.declined = !yes);
    match (question.waits, yes) {
        (Some(waits), true) => waits.return_value(None),
        (waits, _) => {
            if let Some(waits) = waits {
                waits.return_dbus_error(REJECTED, "The person said no.");
            }
            // Not every radio ends a pairing by itself when it hears a no.
            if let Some(bus) = bus() {
                let device = question.device.as_str();
                let _ = call(&bus, device, DEVICE, "CancelPairing", None, 10_000).await;
            }
        }
    }
    tell();
    Ok(())
}

/// Lets a connected device go. It stays paired.
pub async fn disconnect(id: &str) -> Result<(), Trouble> {
    let (bus, _, devices) = reach().await?;
    let device = find(&devices, id)?;
    let done = call(&bus, &device.path, DEVICE, "Disconnect", None, 10_000).await;
    done.map(|_| ())
        .map_err(|error| explain(&error, false, &label(&device)))
}

/// Forgets a device and its keys. To use it again it has to be paired again.
pub async fn forget(id: &str) -> Result<(), Trouble> {
    let (bus, radio, devices) = reach().await?;
    let device = find(&devices, id)?;
    let input = glib::Variant::tuple_from_iter([object(&device.path)]);
    let done = call(
        &bus,
        &radio.path,
        ADAPTER,
        "RemoveDevice",
        Some(input),
        10_000,
    )
    .await;
    done.map(|_| ())
        .map_err(|error| explain(&error, false, &label(&device)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, paired: bool, connected: bool, heard: Option<i16>) -> Device {
        Device {
            path: format!("/org/bluez/hci0/dev_{name}"),
            name: Some(name.to_owned()).filter(|name| !name.is_empty()),
            icon: "audio-headset".to_owned(),
            paired,
            connected,
            heard,
            battery: None,
        }
    }

    fn names(listed: &[Value]) -> Vec<&str> {
        let each = listed.iter();
        each.map(|line| line["name"].as_str().unwrap()).collect()
    }

    #[test]
    fn lists_connected_then_paired_then_the_nearest() {
        let devices = [
            device("Far", false, false, Some(-90)),
            device("Zither", true, false, None),
            device("Near", false, false, Some(-40)),
            device("Mouse", true, true, None),
            device("Amp", true, false, None),
            device("Quiet", false, false, None),
        ];
        let listed = shown(&devices, |path| path.to_owned());
        assert_eq!(
            names(&listed),
            ["Mouse", "Amp", "Zither", "Near", "Far", "Quiet"]
        );
        assert_eq!(listed[0]["connected"], true);
        assert_eq!(listed[3]["strength"], 0.92);
        assert_eq!(listed[1]["strength"], Value::Null);
    }

    #[test]
    fn leaves_out_a_device_heard_with_no_name() {
        let mut kept = device("", true, false, None);
        kept.path.push_str("kept");
        let devices = [device("", false, false, Some(-50)), kept];
        // One paired is shown even so: the person has to be able to forget it.
        assert_eq!(
            names(&shown(&devices, |path| path.to_owned())),
            ["Unnamed device"]
        );
    }

    #[test]
    fn tells_of_no_more_devices_than_its_limit() {
        let devices: Vec<Device> = (0..MOST + 9)
            .map(|at| device(&format!("d{at}"), false, false, Some(-60)))
            .collect();
        assert_eq!(shown(&devices, |path| path.to_owned()).len(), MOST);
    }

    #[test]
    fn says_what_kind_of_thing_a_device_is() {
        assert_eq!(kind("audio-headphones"), "audio");
        assert_eq!(kind("input-keyboard"), "keyboard");
        assert_eq!(kind("input-mouse"), "mouse");
        assert_eq!(kind("phone"), "phone");
        assert_eq!(kind(""), "other");
    }

    #[test]
    fn says_how_well_a_device_is_heard() {
        assert_eq!(strength(-20), 1.0);
        assert_eq!(strength(-65), 0.5);
        assert_eq!(strength(-120), 0.0);
    }

    #[test]
    fn never_calls_a_device_by_its_address() {
        let address = "AA:BB:CC:DD:EE:FF";
        assert_eq!(called(Some("AA-BB-CC-DD-EE-FF"), None, address), None);
        assert_eq!(called(Some(address), None, address), None);
        let named = called(Some("AA-BB-CC-DD-EE-FF"), Some("Pebble"), address);
        assert_eq!(named.as_deref(), Some("Pebble"));
        let renamed = called(Some("Desk speaker"), Some("JBL 3"), address);
        assert_eq!(renamed.as_deref(), Some("Desk speaker"));
    }

    #[test]
    fn reads_the_name_and_the_words_of_an_error() {
        let failed = "GDBus.Error:org.bluez.Error.Failed: br-connection-page-timeout";
        assert_eq!(
            parts(failed),
            ("org.bluez.Error.Failed", "br-connection-page-timeout")
        );
        let bare = "GDBus.Error:org.bluez.Error.AuthenticationFailed: Authentication Failed";
        assert_eq!(parts(bare).0, "org.bluez.Error.AuthenticationFailed");
        assert_eq!(parts("Timeout was reached"), ("", "Timeout was reached"));
    }

    #[test]
    fn says_why_a_device_was_not_connected() {
        let said = |error: &str, words: &str, pairing: bool| {
            let why = why(error, words, pairing, "Buds");
            (why.name, why.message)
        };
        let refused = said("org.bluez.Error.AuthenticationRejected", "", true);
        assert_eq!(
            refused,
            ("AbortError", "Buds said no to pairing.".to_owned())
        );
        let stopped = said("org.bluez.Error.AuthenticationCanceled", "", true);
        assert_eq!(stopped.0, "AbortError");
        let wrong = said("org.bluez.Error.AuthenticationFailed", "", true);
        assert_eq!(wrong.0, "SecurityError");
        let asleep = said(
            "org.bluez.Error.Failed",
            "br-connection-page-timeout",
            false,
        );
        assert_eq!(asleep.0, "NotFoundError");
        assert_eq!(
            asleep.1,
            "Buds did not answer. It may be off, asleep or out of reach."
        );
        let shut = said("org.bluez.Error.Failed", "br-connection-refused", false);
        assert_eq!(shut.1, "Buds refused the connection.");
        let useless = said(
            "org.bluez.Error.Failed",
            "br-connection-profile-unavailable",
            false,
        );
        assert_eq!(useless.0, "NotSupportedError");
        let late = said("TimedOut", "", true);
        assert_eq!(
            late,
            (
                "TimeoutError",
                "Buds did not finish pairing in time.".to_owned()
            )
        );
        let other = said("org.bluez.Error.Failed", "Something else.", false);
        assert_eq!(
            other,
            (
                "NetworkError",
                "Buds could not be connected. BlueZ says: Something else.".to_owned()
            )
        );
    }

    #[test]
    fn names_each_device_once_for_a_page() {
        let first = id("/org/bluez/hci0/dev_A");
        let second = id("/org/bluez/hci0/dev_B");
        assert_ne!(first, second);
        assert_eq!(id("/org/bluez/hci0/dev_A"), first);
        assert_eq!(meant(&second).as_deref(), Some("/org/bluez/hci0/dev_B"));
        assert_eq!(meant("d0"), None);
        assert_eq!(meant("d99"), None);
        assert_eq!(meant("/org/bluez/hci0/dev_A"), None);
    }
}
