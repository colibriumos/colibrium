//! Shortcuts: keys that open an app or a program. Hyprland holds every
//! shortcut, the desktop's own and the person's. The person's are kept in a
//! file that the compositor's settings read when it starts, one to a line,
//! as text that is never run. A change is told to the running compositor
//! too. A page says which keys were pressed and what to open. It never
//! gives a command: a shortcut opens something installed, and nothing else.
use crate::{
    app, hyprland, programs,
    wifi::{Trouble, trouble},
};
use serde_json::{Value, json};
use std::{env, fs, path::PathBuf};

/// The keys held with another, as Hyprland numbers them.
const SHIFT: u32 = 1;
const CTRL: u32 = 4;
const ALT: u32 = 8;
const SUPER: u32 = 64;
const HELD: [(u32, &str); 4] = [
    (SUPER, "SUPER"),
    (CTRL, "CTRL"),
    (ALT, "ALT"),
    (SHIFT, "SHIFT"),
];

/// The most shortcuts a person keeps.
const MOST: usize = 100;

/// Keys pressed together: the ones held, and the one pressed with them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    /// SHIFT, CTRL, ALT and SUPER, added up.
    pub held: u32,
    /// The key, as Hyprland's settings name it: E, RETURN, code:20.
    pub key: String,
}

/// The keys a shortcut can use, as a page names them and as Hyprland does.
/// The number keys, minus and equals go by their place on the keyboard, as
/// the desktop's own shortcuts do.
const NAMED: [(&str, &str); 34] = [
    ("Digit1", "code:10"),
    ("Digit2", "code:11"),
    ("Digit3", "code:12"),
    ("Digit4", "code:13"),
    ("Digit5", "code:14"),
    ("Digit6", "code:15"),
    ("Digit7", "code:16"),
    ("Digit8", "code:17"),
    ("Digit9", "code:18"),
    ("Digit0", "code:19"),
    ("Minus", "code:20"),
    ("Equal", "code:21"),
    ("Space", "SPACE"),
    ("Enter", "RETURN"),
    ("Tab", "TAB"),
    ("Escape", "ESCAPE"),
    ("Backspace", "BACKSPACE"),
    ("Delete", "DELETE"),
    ("Insert", "INSERT"),
    ("Home", "HOME"),
    ("End", "END"),
    ("PageUp", "PAGE_UP"),
    ("PageDown", "PAGE_DOWN"),
    ("ArrowLeft", "LEFT"),
    ("ArrowRight", "RIGHT"),
    ("ArrowUp", "UP"),
    ("ArrowDown", "DOWN"),
    ("Comma", "COMMA"),
    ("Period", "PERIOD"),
    ("Slash", "SLASH"),
    ("Semicolon", "SEMICOLON"),
    ("BracketLeft", "BRACKETLEFT"),
    ("BracketRight", "BRACKETRIGHT"),
    ("Backquote", "GRAVE"),
];

/// Hyprland's name for the key a page calls `code`, as a browser does:
/// KeyE, Digit1, F5, ArrowLeft. `None` for a key a shortcut cannot use.
pub fn key(code: &str) -> Option<String> {
    if let Some(letter) = code.strip_prefix("Key")
        && letter.len() == 1
        && letter.bytes().all(|b| b.is_ascii_uppercase())
    {
        return Some(letter.to_owned());
    }
    if let Some(number) = code.strip_prefix('F')
        && let Ok(1..=12) = number.parse::<u8>()
        && !number.starts_with('0')
    {
        return Some(code.to_owned());
    }
    let named = NAMED.iter().find(|(page, _)| *page == code);
    named.map(|(_, hyprland)| (*hyprland).to_owned())
}

/// What a person reads for one of Hyprland's keys.
pub fn label(key: &str) -> String {
    let coded = key
        .strip_prefix("code:")
        .and_then(|code| code.parse::<u32>().ok());
    let plain = match (coded, key.to_ascii_uppercase().as_str()) {
        (Some(code @ 10..=18), _) => return (code - 9).to_string(),
        (Some(19), _) => "0",
        (Some(20), _) => "-",
        (Some(21), _) => "=",
        (_, "RETURN") => "Return",
        (_, "SPACE") => "Space",
        (_, "ESCAPE") => "Escape",
        (_, "TAB") => "Tab",
        (_, "BACKSPACE") => "Backspace",
        (_, "DELETE") => "Delete",
        (_, "INSERT") => "Insert",
        (_, "HOME") => "Home",
        (_, "END") => "End",
        (_, "PAGE_UP" | "PRIOR") => "Page up",
        (_, "PAGE_DOWN" | "NEXT") => "Page down",
        (_, "LEFT") => "Left",
        (_, "RIGHT") => "Right",
        (_, "UP") => "Up",
        (_, "DOWN") => "Down",
        (_, "COMMA") => ",",
        (_, "PERIOD") => ".",
        (_, "SLASH") => "/",
        (_, "SEMICOLON") => ";",
        (_, "BRACKETLEFT") => "[",
        (_, "BRACKETRIGHT") => "]",
        (_, "GRAVE") => "`",
        (_, "XF86AUDIORAISEVOLUME") => "Volume up",
        (_, "XF86AUDIOLOWERVOLUME") => "Volume down",
        (_, "XF86AUDIOMUTE") => "Mute",
        (_, "MOUSE:272") => "Left button",
        (_, "MOUSE:273") => "Right button",
        (_, upper) if upper.len() <= 3 => return upper.to_owned(),
        _ => return key.to_owned(),
    };
    plain.to_owned()
}

impl Keys {
    /// As Hyprland's settings write it: SUPER + SHIFT + E.
    pub fn written(&self) -> String {
        let held = HELD.iter().filter(|(bit, _)| self.held & bit != 0);
        let mut parts: Vec<&str> = held.map(|(_, name)| *name).collect();
        parts.push(&self.key);
        parts.join(" + ")
    }

    /// As a person reads it: Super + Shift + E.
    pub fn read(&self) -> String {
        let held = HELD.iter().filter(|(bit, _)| self.held & bit != 0);
        let mut parts: Vec<String> = held
            .map(|(_, name)| name[..1].to_owned() + &name[1..].to_lowercase())
            .collect();
        parts.push(label(&self.key));
        parts.join(" + ")
    }

    /// Reads what `written` wrote. `None` for anything else, so a line of
    /// the file that someone changed by hand is left out, not run.
    pub fn parse(written: &str) -> Option<Keys> {
        let mut parts: Vec<&str> = written.split(" + ").collect();
        let key = parts.pop()?;
        // A letter or a function key is named alike by a page and by Hyprland.
        let usable = NAMED.iter().any(|(_, known)| *known == key)
            || ["Key", ""]
                .iter()
                .any(|start| self::key(&format!("{start}{key}")).as_deref() == Some(key));
        let mut held = 0;
        for part in parts {
            let (bit, _) = HELD.iter().find(|(_, name)| *name == part)?;
            held |= bit;
        }
        let keys = Keys {
            held,
            key: key.to_owned(),
        };
        (usable && keys.written() == written && allowed(held).is_ok()).then_some(keys)
    }

    /// Whether both are the same keys, however the key's name is cased.
    fn alike(&self, other: &Keys) -> bool {
        self.held == other.held && self.key.eq_ignore_ascii_case(&other.key)
    }

    /// These keys as the desktop writes them, if they can be a shortcut the
    /// person sets: `None` for a volume key, a mouse button and the like.
    fn settled(&self) -> Option<Keys> {
        let key = match self.key.starts_with("code:") {
            true => self.key.clone(),
            false => self.key.to_ascii_uppercase(),
        };
        let keys = Keys {
            held: self.held,
            key,
        };
        Keys::parse(&keys.written())
    }
}

/// A shortcut is pressed with Super, or with Ctrl and Alt together. Keys
/// held with less are what programs use themselves: Ctrl + C, Alt + F4.
fn allowed(held: u32) -> Result<(), &'static str> {
    match held & SUPER != 0 || held & (CTRL | ALT) == CTRL | ALT {
        true => Ok(()),
        false => Err("A shortcut is pressed with Super, or with Ctrl and Alt together."),
    }
}

/// Reads { super, ctrl, alt, shift, code } from a page: what was held, and
/// the key as a browser names its place. Says why they cannot be a shortcut.
pub fn pressed(input: &Value) -> Result<Keys, &'static str> {
    let mut held = 0;
    for (name, bit) in [
        ("super", SUPER),
        ("ctrl", CTRL),
        ("alt", ALT),
        ("shift", SHIFT),
    ] {
        match &input[name] {
            Value::Bool(true) => held |= bit,
            Value::Bool(false) | Value::Null => {}
            _ => return Err("Expected super, ctrl, alt and shift as true or false."),
        }
    }
    let code = input["code"]
        .as_str()
        .ok_or("Expected the code of the key pressed.")?;
    let key = key(code).ok_or("That key cannot be part of a shortcut.")?;
    allowed(held)?;
    Ok(Keys { held, key })
}

/// Whether this could name something a shortcut opens: an app, or a program.
pub fn opens(id: &str) -> bool {
    app::valid(id) || programs::named(id)
}

/// What the person keeps: shortcuts of their own, and the desktop's
/// shortcuts they gave other keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// The keys, and the app or program they open.
    pub own: Vec<(Keys, String)>,
    /// The keys one of the desktop's shortcuts has in its settings, and the
    /// keys the person gave it.
    pub moved: Vec<(Keys, Keys)>,
}

/// The file's lines. A shortcut of the person's is the keys, a tab, and what
/// they open. One of the desktop's with other keys is its own keys, a tab,
/// an equals sign and the keys it has now. A line that is neither is left out.
pub fn lines(text: &str) -> Kept {
    let mut kept = Kept::default();
    for line in text.lines() {
        let Some((keys, rest)) = line.split_once('\t') else {
            continue;
        };
        let Some(keys) = Keys::parse(keys) else {
            continue;
        };
        if let Some(now) = rest.strip_prefix('=') {
            let Some(now) = Keys::parse(now).filter(|now| *now != keys) else {
                continue;
            };
            let known = |(from, to): &(Keys, Keys)| *from == keys || *to == now;
            if kept.moved.len() < MOST && !kept.moved.iter().any(known) {
                kept.moved.push((keys, now));
            }
        } else if opens(rest)
            && kept.own.len() < MOST
            && !kept.own.iter().any(|(other, _)| *other == keys)
        {
            kept.own.push((keys, rest.to_owned()));
        }
    }
    kept
}

fn text(kept: &Kept) -> String {
    let own = |(keys, id): &(Keys, String)| format!("{}\t{id}\n", keys.written());
    let moved = |(from, to): &(Keys, Keys)| format!("{}\t={}\n", from.written(), to.written());
    let own: String = kept.own.iter().map(own).collect();
    own + &kept.moved.iter().map(moved).collect::<String>()
}

/// What a shortcut does, and which group of shortcuts it belongs to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    pub group: String,
    /// What it does, in the settings' words. For one that opens an app or a
    /// program it is what that is called.
    pub does: String,
    /// The app or program it opens, if that is all it does.
    pub app: Option<String>,
}

/// The group every shortcut of the person's is in.
const YOURS: &str = "Yours";

/// Reads "Group: what it does", as the desktop's settings describe each
/// shortcut. One that says nothing, or names no group, is among the others.
/// "Group: @name" is one that opens the app or program of that name: the
/// settings do not say what it is called, the app does.
fn described(description: &str) -> Use {
    let (group, does) = match description.split_once(": ") {
        Some((group, does)) if !group.contains(' ') => (group, does),
        _ => ("Other", description),
    };
    let app = does.strip_prefix('@').filter(|id| opens(id));
    Use {
        group: group.to_owned(),
        does: does.to_owned(),
        app: app.map(str::to_owned),
    }
}

/// The same, with a shortcut that opens something said by what that is
/// called. `named` gives the name of an app or program that is installed.
fn called(mut used: Use, named: &impl Fn(&str) -> Option<String>) -> Use {
    if let Some(id) = &used.app {
        used.does = opening(id, named);
    }
    used
}

/// One of Hyprland's shortcuts, from its own list: the keys, and what its
/// settings say it does.
fn bound(entry: &Value) -> Option<(Keys, Use)> {
    // One that works only while the keys of a new shortcut are read.
    if !entry["submap"].as_str().unwrap_or("").is_empty() {
        return None;
    }
    let held = u32::try_from(entry["modmask"].as_u64()?).ok()?;
    let key = match entry["keycode"].as_u64().unwrap_or(0) {
        0 => entry["key"].as_str()?.to_owned(),
        code => format!("code:{code}"),
    };
    // Caps Lock and the like are not part of a shortcut.
    let held = held & (SHIFT | CTRL | ALT | SUPER);
    let said = described(entry["description"].as_str().unwrap_or(""));
    Some((Keys { held, key }, said))
}

/// Hyprland's list of shortcuts, read.
fn bounds(binds: &str) -> Vec<(Keys, Use)> {
    let binds: Value = serde_json::from_str(binds).unwrap_or(Value::Null);
    let used = binds.as_array().map(Vec::as_slice).unwrap_or_default();
    used.iter().filter_map(bound).collect()
}

/// What already uses these keys, from Hyprland's list: `None` if nothing
/// does. Its words for what it does may be empty.
pub fn taken(binds: &str, keys: &Keys) -> Option<Use> {
    let mut used = bounds(binds).into_iter();
    used.find(|(other, _)| keys.alike(other))
        .map(|(_, said)| said)
}

/// What a shortcut that opens an app or a program is listed as: what that
/// is called. `named` gives the name, if it is installed.
fn opening(id: &str, named: &impl Fn(&str) -> Option<String>) -> String {
    named(id).unwrap_or_else(|| format!("{id}, which is not installed"))
}

/// The keys one of the desktop's shortcuts has in its settings, when the
/// person gave it the keys `now`.
fn was<'a>(kept: &'a Kept, now: &Keys) -> Option<&'a Keys> {
    let moved = kept.moved.iter().find(|(_, to)| to == now);
    moved.map(|(from, _)| from)
}

/// Every shortcut as a page is told of it: { keys, does, group, yours, app,
/// fixed, was }. `app` is the app or program it opens, when that is all it
/// does, and `does` is then what that is called. `fixed` is true for one whose keys cannot be changed, such
/// as a volume key. `was` is the keys the desktop gave a shortcut that the
/// person has since changed, and null for the rest. The person's come
/// first, then the desktop's in the order of its settings. `named` gives
/// what an app or program is called, if it is installed.
pub fn listed(binds: &str, kept: &Kept, named: impl Fn(&str) -> Option<String>) -> Vec<Value> {
    let mut all: Vec<Value> = kept
        .own
        .iter()
        .map(|(keys, id)| {
            let does = opening(id, &named);
            json!({ "keys": keys.read(), "does": does, "group": YOURS, "yours": true, "app": id,
                "fixed": false, "was": null })
        })
        .collect();
    for (keys, said) in bounds(binds) {
        if kept.own.iter().any(|(own, _)| own.alike(&keys)) {
            continue;
        }
        let said = called(said, &named);
        let settled = keys.settled();
        let was = settled.as_ref().and_then(|now| was(kept, now));
        all.push(
            json!({ "keys": keys.read(), "does": said.does, "group": said.group, "yours": false,
            "app": said.app, "fixed": settled.is_none(), "was": was.map(Keys::read) }),
        );
    }
    all
}

fn file() -> Option<PathBuf> {
    let state = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/state")))?;
    Some(state.join("colibrium/keys"))
}

/// What the person keeps, as the file has it.
pub fn kept() -> Kept {
    let kept = file().and_then(|file| fs::read_to_string(file).ok());
    lines(&kept.unwrap_or_default())
}

fn keep(kept: &Kept) -> Result<(), Trouble> {
    let failed = || trouble(500, "NotReadableError", "The shortcut could not be kept.");
    let file = file().ok_or_else(failed)?;
    let folder = file.parent().ok_or_else(failed)?;
    fs::create_dir_all(folder).map_err(|_| failed())?;
    // Written whole beside the file and then put in its place.
    let beside = file.with_extension("new");
    let written = fs::write(&beside, text(kept)).and_then(|()| fs::rename(&beside, &file));
    written.map_err(|_| failed())
}

/// Hyprland's list of shortcuts, or why it could not be read.
fn binds() -> Result<String, Trouble> {
    hyprland::binds().ok_or_else(|| {
        let message = "The desktop could not read the compositor's shortcuts.";
        trouble(500, "NotReadableError", message)
    })
}

/// Every shortcut now. `named` gives what an app or program is called.
pub fn now(named: impl Fn(&str) -> Option<String>) -> Result<Value, Trouble> {
    Ok(Value::Array(listed(&binds()?, &kept(), named)))
}

/// What uses these keys now, with the person's own shortcuts described by
/// what they open.
fn user(keys: &Keys, named: &impl Fn(&str) -> Option<String>) -> Result<Option<Use>, Trouble> {
    if let Some((_, id)) = kept().own.iter().find(|(other, _)| other == keys) {
        return Ok(Some(Use {
            group: YOURS.to_owned(),
            does: opening(id, named),
            app: Some(id.clone()),
        }));
    }
    let used = taken(&binds()?, keys);
    Ok(used.map(|used| called(used, named)))
}

/// What a page shows for keys the person pressed, before they are kept:
/// { keys, taken }. `taken` is null, or { group, does }: the shortcut that
/// already uses them.
pub fn name(keys: &Keys, named: impl Fn(&str) -> Option<String>) -> Result<Value, Trouble> {
    let taken = user(keys, &named)?;
    let taken = taken.map(|used| json!({ "group": used.group, "does": used.does }));
    Ok(json!({ "keys": keys.read(), "taken": taken }))
}

/// The line that tells the running compositor of a shortcut. Its settings
/// define `clbr_key`, which checks both words again and builds the command.
fn told(keys: &Keys, id: &str) -> String {
    format!("clbr_key(\"{}\", \"{id}\")", keys.written())
}

/// What a page is told when it names no shortcut.
pub fn unread() -> Trouble {
    trouble(400, "TypeError", "Expected the keys of a shortcut.")
}

/// What a page is told when the keys it gives cannot be a shortcut.
pub fn unusable(why: &str) -> Trouble {
    trouble(400, "TypeError", why)
}

/// Whether the running compositor holds these keys now, for the person or
/// for the desktop. It answers "ok" to a line it turned down as well, so its
/// list is read again after each change.
fn holds(keys: &Keys, yours: bool) -> bool {
    let used = binds().map(|binds| taken(&binds, keys));
    matches!(used, Ok(Some(used)) if (used.group == YOURS) == yours)
}

fn turned_down() -> Trouble {
    let message = "The compositor did not take that shortcut.";
    trouble(502, "NetworkError", message)
}

/// Adds a shortcut that opens `id`, an app or a program that is installed.
/// Keys that already do something are refused, with what they do.
pub fn add(keys: &Keys, id: &str, named: impl Fn(&str) -> Option<String>) -> Result<(), Trouble> {
    let mut kept = kept();
    if kept.own.len() >= MOST {
        let message = format!("There are {MOST} shortcuts already. Remove one first.");
        return Err(trouble(409, "QuotaExceededError", message));
    }
    if let Some(used) = user(keys, &named)? {
        return Err(trouble(409, "InvalidStateError", in_use(keys, &used)));
    }
    kept.own.push((keys.clone(), id.to_owned()));
    keep(&kept)?;
    if hyprland::eval(&told(keys, id)).is_err() || !holds(keys, true) {
        kept.own.pop();
        let _ = keep(&kept);
        return Err(turned_down());
    }
    Ok(())
}

/// Removes one of the person's shortcuts, named as a person reads it. The
/// desktop's own cannot be removed.
pub fn remove(read: &str) -> Result<(), Trouble> {
    let mut kept = kept();
    let Some(at) = kept.own.iter().position(|(keys, _)| keys.read() == read) else {
        let message = format!("{read} is not a shortcut of yours.");
        return Err(trouble(404, "NotFoundError", message));
    };
    let (keys, _) = kept.own.remove(at);
    keep(&kept)?;
    // If the compositor does not hear of it, the key still works until the next start.
    let _ = hyprland::eval(&format!("hl.unbind(\"{}\")", keys.written()));
    Ok(())
}

/// One of the desktop's shortcuts that can have other keys, found by the
/// keys a person reads for it: the keys it has now, and the keys its
/// settings give it.
fn desktops(binds: &str, kept: &Kept, read: &str) -> Option<(Keys, Keys)> {
    let mut used = bounds(binds).into_iter();
    let (keys, _) = used.find(|(keys, said)| said.group != YOURS && keys.read() == read)?;
    let now = keys.settled()?;
    let from = was(kept, &now).cloned().unwrap_or_else(|| now.clone());
    Some((now, from))
}

/// The line that moves one of the desktop's shortcuts in the running
/// compositor. Its settings define `clbr_move`, which finds the shortcut by
/// the keys they gave it and checks the new ones again.
fn moving(from: &Keys, to: &Keys) -> String {
    format!("clbr_move(\"{}\", \"{}\")", from.written(), to.written())
}

/// Gives the shortcut that now has the keys `read`, as a person reads
/// them, the keys `to`: one of the person's, or one of the desktop's.
/// Keys that already do something are refused, with what they do.
pub fn set(read: &str, to: &Keys, named: impl Fn(&str) -> Option<String>) -> Result<(), Trouble> {
    let mut kept = kept();
    let before = kept.clone();
    let taken = |to: &Keys| match user(to, &named)? {
        Some(used) => Err(trouble(409, "InvalidStateError", in_use(to, &used))),
        None => Ok(()),
    };
    if let Some(at) = kept.own.iter().position(|(keys, _)| keys.read() == read) {
        let (from, id) = kept.own[at].clone();
        if from == *to {
            return Ok(());
        }
        taken(to)?;
        kept.own[at].0 = to.clone();
        keep(&kept)?;
        let _ = hyprland::eval(&format!("hl.unbind(\"{}\")", from.written()));
        if hyprland::eval(&told(to, &id)).is_err() || !holds(to, true) {
            let _ = keep(&before);
            let _ = hyprland::eval(&told(&from, &id));
            return Err(turned_down());
        }
        return Ok(());
    }
    let Some((now, from)) = desktops(&binds()?, &kept, read) else {
        let message = format!("{read} is not a shortcut whose keys can be changed.");
        return Err(trouble(404, "NotFoundError", message));
    };
    if now == *to {
        return Ok(());
    }
    taken(to)?;
    kept.moved.retain(|(other, _)| *other != from);
    if *to != from {
        kept.moved.push((from.clone(), to.clone()));
    }
    keep(&kept)?;
    if hyprland::eval(&moving(&from, to)).is_err() || !holds(to, false) || holds(&now, false) {
        let _ = keep(&before);
        let _ = hyprland::eval(&moving(&from, &now));
        return Err(turned_down());
    }
    Ok(())
}

/// Gives one of the desktop's shortcuts the keys of its settings again.
/// `read` is the keys it has now, as a person reads them.
pub fn reset(read: &str, named: impl Fn(&str) -> Option<String>) -> Result<(), Trouble> {
    let Some((_, from)) = desktops(&binds()?, &kept(), read) else {
        let message = format!("{read} is not a shortcut of the desktop's.");
        return Err(trouble(404, "NotFoundError", message));
    };
    set(read, &from, named)
}

/// Stops the desktop's shortcuts from running while this process's window
/// reads the keys of a new one, so that keys in use reach it too, or lets
/// them run again. The compositor's settings end it at Escape, when another
/// window takes the keyboard, and after ten seconds.
pub fn listen(on: bool) -> Result<(), Trouble> {
    let line = match on {
        true => format!("clbr_keys_read({})", std::process::id()),
        false => "clbr_keys_heard()".to_owned(),
    };
    hyprland::eval(&line).map_err(|_| {
        let message = "The compositor did not stop its shortcuts.";
        trouble(502, "NetworkError", message)
    })
}

/// Says that keys are taken, and by which shortcut.
pub fn in_use(keys: &Keys, used: &Use) -> String {
    match used.does.is_empty() {
        true => format!("{} is already in use.", keys.read()),
        false => format!(
            "{} is already in use by \"{}\", under {}.",
            keys.read(),
            used.does,
            used.group
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(held: u32, key: &str) -> Keys {
        Keys {
            held,
            key: key.to_owned(),
        }
    }

    const BINDS: &str = r#"[
        {"modmask": 64, "key": "SPACE", "keycode": 0, "description": "Apps: Shows the launcher"},
        {"modmask": 64, "key": "", "keycode": 20, "description": "Tiles: Makes the window narrower"},
        {"modmask": 65, "key": "TAB", "keycode": 0, "description": ""},
        {"modmask": 0, "key": "XF86AudioMute", "keycode": 0, "description": "Sound: Mutes the sound"},
        {"modmask": 64, "key": "E", "keycode": 0, "description": "Yours: @files.desktop"},
        {"modmask": 64, "key": "S", "keycode": 0, "description": "Apps: @system"},
        {"modmask": 64, "key": "R", "keycode": 0, "description": "Apps: @rm -rf"}
    ]"#;

    #[test]
    fn names_a_key_as_the_compositor_does() {
        assert_eq!(key("KeyE").as_deref(), Some("E"));
        assert_eq!(key("Digit1").as_deref(), Some("code:10"));
        assert_eq!(key("Digit0").as_deref(), Some("code:19"));
        assert_eq!(key("F5").as_deref(), Some("F5"));
        assert_eq!(key("F12").as_deref(), Some("F12"));
        assert_eq!(key("ArrowLeft").as_deref(), Some("LEFT"));
        for unusable in [
            "F13",
            "F0",
            "F05",
            "Keye",
            "KeyEE",
            "ShiftLeft",
            "MetaLeft",
            "",
            "E",
        ] {
            assert_eq!(key(unusable), None, "{unusable}");
        }
    }

    #[test]
    fn writes_keys_for_the_compositor_and_for_a_person() {
        let pressed = keys(SUPER | SHIFT, "E");
        assert_eq!(pressed.written(), "SUPER + SHIFT + E");
        assert_eq!(pressed.read(), "Super + Shift + E");
        assert_eq!(keys(CTRL | ALT, "code:10").read(), "Ctrl + Alt + 1");
        assert_eq!(keys(SUPER, "PAGE_UP").read(), "Super + Page up");
        assert_eq!(keys(SUPER, "code:20").read(), "Super + -");
    }

    #[test]
    fn takes_keys_held_with_super_or_with_ctrl_and_alt() {
        let page = |held: Value, code: &str| {
            let mut input = held;
            input["code"] = json!(code);
            pressed(&input)
        };
        assert_eq!(page(json!({ "super": true }), "KeyE"), Ok(keys(SUPER, "E")));
        let both = page(
            json!({ "ctrl": true, "alt": true, "shift": true }),
            "Digit2",
        );
        assert_eq!(both, Ok(keys(CTRL | ALT | SHIFT, "code:11")));
        for held in [
            json!({}),
            json!({ "ctrl": true }),
            json!({ "alt": true, "shift": true }),
        ] {
            let refused = page(held, "KeyC");
            assert_eq!(
                refused,
                Err("A shortcut is pressed with Super, or with Ctrl and Alt together.")
            );
        }
        assert!(page(json!({ "super": true }), "MetaLeft").is_err());
        assert!(page(json!({ "super": "yes" }), "KeyE").is_err());
        assert!(pressed(&json!({ "super": true })).is_err());
    }

    #[test]
    fn reads_only_lines_it_could_have_written() {
        let text = "SUPER + E\torg.gnome.Nautilus.desktop\n\
            CTRL + ALT + code:10\tsystem\n\
            SUPER + E\tgallery\n\
            CTRL + C\tgallery\n\
            SUPER + E; rm -rf\tgallery\n\
            SUPER + X\t../../bin/sh\n\
            SUPER +  X\tgallery\n\
            SHIFT + SUPER + X\tgallery\n\
            SUPER + Q\thl.dsp.exit()\n\
            nonsense\n";
        let kept = lines(text);
        assert_eq!(
            kept.own,
            [
                (keys(SUPER, "E"), "org.gnome.Nautilus.desktop".to_owned()),
                (keys(CTRL | ALT, "code:10"), "system".to_owned()),
            ]
        );
        assert_eq!(kept.moved, []);
        assert_eq!(lines(&super::text(&kept)), kept);
    }

    #[test]
    fn reads_the_desktops_shortcuts_that_were_given_other_keys() {
        let text = "SUPER + B\t=SUPER + SHIFT + B\n\
            SUPER + code:20\t=CTRL + ALT + code:20\n\
            SUPER + B\t=SUPER + X\n\
            SUPER + G\t=SUPER + SHIFT + B\n\
            SUPER + M\t=SUPER + M\n\
            SUPER + S\t=ALT + S\n\
            XF86AudioMute\t=SUPER + F1\n\
            SUPER + J\t=SUPER + J\"); hl.dsp.exit() --\n\
            SUPER + E\tgallery\n";
        let kept = lines(text);
        assert_eq!(
            kept.moved,
            [
                (keys(SUPER, "B"), keys(SUPER | SHIFT, "B")),
                (keys(SUPER, "code:20"), keys(CTRL | ALT, "code:20")),
            ]
        );
        assert_eq!(kept.own, [(keys(SUPER, "E"), "gallery".to_owned())]);
        assert_eq!(lines(&super::text(&kept)), kept);
        assert_eq!(
            moving(&kept.moved[0].0, &kept.moved[0].1),
            "clbr_move(\"SUPER + B\", \"SUPER + SHIFT + B\")"
        );
    }

    #[test]
    fn keeps_no_more_than_its_limit() {
        let letters = ["A", "B", "C", "D", "F", "G", "H", "I", "J", "K", "L", "M"];
        let mut text = String::new();
        for held in [SUPER, SUPER | SHIFT, SUPER | CTRL, SUPER | ALT, CTRL | ALT] {
            for letter in letters {
                text += &format!("{}\tgallery\n", keys(held, letter).written());
            }
            for number in 10..=21 {
                let number = format!("code:{number}");
                text += &format!("{}\tgallery\n", keys(held, &number).written());
            }
        }
        assert_eq!(text.lines().count(), 120);
        assert_eq!(lines(&text).own.len(), MOST);
    }

    #[test]
    fn says_what_already_uses_keys() {
        let does = |held: u32, key: &str| {
            let used = taken(BINDS, &keys(held, key));
            used.map(|used| format!("{}/{}", used.group, used.does))
        };
        assert_eq!(
            does(SUPER, "SPACE").as_deref(),
            Some("Apps/Shows the launcher")
        );
        assert_eq!(
            does(SUPER, "code:20").as_deref(),
            Some("Tiles/Makes the window narrower")
        );
        assert_eq!(does(SUPER | SHIFT, "TAB").as_deref(), Some("Other/"));
        let launcher = taken(BINDS, &keys(SUPER, "SPACE")).unwrap();
        assert_eq!(
            in_use(&keys(SUPER, "SPACE"), &launcher),
            "Super + Space is already in use by \"Shows the launcher\", under Apps."
        );
        let silent = taken(BINDS, &keys(SUPER | SHIFT, "TAB")).unwrap();
        assert_eq!(
            in_use(&keys(SUPER | SHIFT, "TAB"), &silent),
            "Super + Shift + Tab is already in use."
        );
        assert_eq!(does(SUPER, "TAB"), None);
        assert_eq!(does(SUPER | SHIFT, "SPACE"), None);
        assert_eq!(does(SUPER, "code:21"), None);
        assert_eq!(taken("not a list", &keys(SUPER, "SPACE")), None);
    }

    #[test]
    fn lists_the_persons_shortcuts_before_the_desktops() {
        let kept = Kept {
            own: vec![
                (keys(SUPER, "E"), "files.desktop".to_owned()),
                (keys(CTRL | ALT, "T"), "gone.desktop".to_owned()),
            ],
            moved: vec![(keys(SUPER, "L"), keys(SUPER, "SPACE"))],
        };
        let named = |id: &str| (id == "files.desktop").then(|| "Files".to_owned());
        let all = listed(BINDS, &kept, named);
        let line = |at: usize| {
            let line = &all[at];
            let (keys, does) = (
                line["keys"].as_str().unwrap(),
                line["does"].as_str().unwrap(),
            );
            (keys.to_owned(), does.to_owned(), line["yours"] == true)
        };
        assert_eq!(all.len(), 8);
        assert_eq!(line(0), ("Super + E".into(), "Files".into(), true));
        assert_eq!(all[0]["app"], "files.desktop");
        assert_eq!(
            line(1),
            (
                "Ctrl + Alt + T".into(),
                "gone.desktop, which is not installed".into(),
                true
            )
        );
        assert_eq!(all[0]["group"], "Yours");
        assert_eq!(
            line(2),
            ("Super + Space".into(), "Shows the launcher".into(), false)
        );
        assert_eq!(all[2]["group"], "Apps");
        assert_eq!(all[4]["group"], "Other");
        assert_eq!(line(3).0, "Super + -");
        assert_eq!(line(4).0, "Super + Shift + Tab");
        assert_eq!(line(5), ("Mute".into(), "Mutes the sound".into(), false));
        // One the person gave other keys says which keys the desktop gave it.
        assert_eq!(all[2]["was"], "Super + L");
        assert_eq!(all[3]["was"], Value::Null);
        assert_eq!(all[0]["was"], Value::Null);
        // A key held with nothing cannot be given other keys here.
        let fixed: Vec<bool> = all.iter().map(|line| line["fixed"] == true).collect();
        assert_eq!(
            fixed,
            [false, false, false, false, false, true, false, false]
        );
        // One that opens an app is called what the app is called, by the
        // desktop and not by the settings.
        assert_eq!(line(6).1, "system, which is not installed");
        assert_eq!(all[6]["app"], "system");
        let named = |id: &str| (id == "system").then(|| "System".to_owned());
        let all = listed(BINDS, &kept, named);
        assert_eq!(all[6]["does"], "System");
        assert_eq!(all[6]["group"], "Apps");
        assert_eq!(all[2]["app"], Value::Null);
        // Words after the sign that could not name an app stay words.
        assert_eq!(all[7]["does"], "@rm -rf");
        assert_eq!(all[7]["app"], Value::Null);
        assert_eq!(
            desktops(BINDS, &kept, "Super + Space"),
            Some((keys(SUPER, "SPACE"), keys(SUPER, "L")))
        );
        assert_eq!(
            desktops(BINDS, &kept, "Super + -"),
            Some((keys(SUPER, "code:20"), keys(SUPER, "code:20")))
        );
        assert_eq!(desktops(BINDS, &kept, "Mute"), None);
        assert_eq!(desktops(BINDS, &kept, "Super + E"), None);
    }

    #[test]
    fn tells_the_compositor_only_what_it_checked() {
        let line = told(
            &keys(SUPER | SHIFT, "code:12"),
            "org.gnome.Nautilus.desktop",
        );
        assert_eq!(
            line,
            "clbr_key(\"SUPER + SHIFT + code:12\", \"org.gnome.Nautilus.desktop\")"
        );
        // Nothing that could end either word can be in a name the desktop takes.
        for bad in ["a\"b", "a b", "a\\", "a)", "a;b", "a\nb", ""] {
            assert!(!opens(bad), "{bad}");
        }
    }
}
