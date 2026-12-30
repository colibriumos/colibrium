//! A file the person opens, handed to one of the desktop's own apps.
//!
//! An app says in its manifest which kinds of file it shows:
//! `"opens": ["image/png", "application/pdf"]`. When the person opens such
//! a file, in the file manager or anywhere else, the desktop starts the app
//! with it. The app's page is given that one file to read and no other: it
//! cannot name a file, list a folder or ask for one more. An app that
//! also says `"edits": ["text/plain"]` may write that one file back.
//!
//! A program the desktop wrapped cannot start an app, so it asks at a door
//! on the session bus ([`NAME`]) with the app and the file. The door opens
//! files and does nothing else. It answers only for an app that came with
//! the desktop and a kind that app lists, so the most a program gets by
//! asking is a picture shown to the person.
use crate::{access, app, apps::Apps, place};
use gtk::gio;
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

/// The kinds of file an app may show, by the ending of a file's name.
const KINDS: [(&str, &str); 10] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
    ("avif", "image/avif"),
    ("bmp", "image/bmp"),
    ("ico", "image/vnd.microsoft.icon"),
    ("pdf", "application/pdf"),
];

/// The kind of every file of text, whatever its name ends with: a file
/// is text when its bytes read as text, so a `Makefile` and a `notes.md`
/// are the same kind here. The app tells them apart by the name.
pub const TEXT: &str = "text/plain";

/// The most of a text file an app is handed, and the most it writes back.
pub const MOST: u64 = 10 << 20;

/// How much of a file is read to tell whether it is text.
const TASTE: usize = 1 << 16;

/// What the system calls the kinds of text file, which it tells apart by
/// their names. Its list of programs is told all of them for an app that
/// shows text, or it would send only a `.txt` there. A web page is left
/// to the browser, and a drawing to the app that shows pictures.
const TEXTS: [&str; 52] = [
    "text/plain",
    "text/markdown",
    "text/x-readme",
    "text/x-log",
    "text/csv",
    "text/tab-separated-values",
    "application/json",
    "application/xml",
    "text/xml",
    "application/toml",
    "application/yaml",
    "application/x-yaml",
    "application/x-desktop",
    "text/x-systemd-unit",
    "text/css",
    "text/x-scss",
    "text/javascript",
    "application/javascript",
    "text/x-python",
    "text/x-python3",
    "text/x-shellscript",
    "application/x-shellscript",
    "text/x-csrc",
    "text/x-chdr",
    "text/x-c++src",
    "text/x-c++hdr",
    "text/rust",
    "text/x-go",
    "text/x-java",
    "text/x-kotlin",
    "text/x-csharp",
    "text/x-scala",
    "text/x-lua",
    "text/x-haskell",
    "text/x-elixir",
    "text/julia",
    "text/x-nix",
    "application/x-php",
    "application/x-ruby",
    "application/x-perl",
    "application/sql",
    "application/x-bat",
    "text/x-patch",
    "text/x-makefile",
    "text/x-cmake",
    "text/x-meson",
    "text/x-dockerfile",
    "text/x-tex",
    "text/x-rst",
    "text/x-awk",
    "text/x-sed",
    "text/x-gradle",
];

/// Whether this is a kind of file an app may say it shows.
pub fn known(kind: &str) -> bool {
    kind == TEXT || KINDS.iter().any(|(_, known)| *known == kind)
}

/// Whether these bytes, the start of a file or all of it, read as text:
/// UTF-8 with nothing in it that text does not have. `whole` says that
/// the file ends where the bytes do. A longer file may be cut in the
/// middle of a letter, which is not held against it.
pub fn text(start: &[u8], whole: bool) -> bool {
    // A log with colours in it is still text. Nothing that is text has a zero byte.
    let plain = |text: &str| !text.contains('\0');
    match std::str::from_utf8(start) {
        Ok(text) => plain(text),
        Err(cut) if !whole && cut.error_len().is_none() => {
            plain(std::str::from_utf8(&start[..cut.valid_up_to()]).unwrap_or(""))
        }
        Err(_) => false,
    }
}

/// Whether the file at this path reads as text, by its start.
fn reads_as_text(path: &Path, size: u64) -> bool {
    let mut start = vec![0; TASTE.min(size as usize)];
    let read = fs::File::open(path).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok() && text(&start, size as usize <= TASTE)
}

/// The kind of a file, by its name's ending.
pub fn kind(file: &Path) -> Option<&'static str> {
    let ending = file.extension()?.to_str()?.to_ascii_lowercase();
    let found = KINDS.iter().find(|(known, _)| *known == ending);
    found.map(|(_, kind)| *kind)
}

/// A manifest's `"opens"`: the kinds it lists that the desktop knows.
pub fn opens(file: &Value) -> Vec<String> {
    let listed = file["opens"].as_array().into_iter().flatten();
    let mut kinds: Vec<String> = listed
        .filter_map(|kind| kind.as_str().map(str::to_owned))
        .filter(|kind| known(kind))
        .collect();
    kinds.dedup();
    kinds
}

/// A manifest's `"edits"`: the kinds it writes back, of those it opens.
/// Only text is written back.
pub fn edits(file: &Value, opens: &[String]) -> Vec<String> {
    let listed = file["edits"].as_array().into_iter().flatten();
    let kinds = listed.filter_map(|kind| kind.as_str());
    let mut kinds: Vec<String> = kinds
        .filter(|kind| *kind == TEXT && opens.iter().any(|opens| opens == kind))
        .map(str::to_owned)
        .collect();
    kinds.dedup();
    kinds
}

/// One file handed to an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handed {
    pub path: PathBuf,
    /// Its name, without the folders it lies in.
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    /// Whether the app may write it back: its manifest says it edits this
    /// kind, and the person may write the file.
    pub edits: bool,
}

impl Handed {
    /// What the app's page is told of it. Where it lies is not said.
    pub fn said(&self) -> Value {
        json!({ "name": self.name, "type": self.kind, "size": self.size,
            "edits": self.edits, "address": format!("/desktop/{OPENED}") })
    }
}

/// The address, under `/desktop/`, that the file's bytes are read at,
/// and written to by an app that edits it.
pub const OPENED: &str = "opened";
/// The address to write to when the person said to write over a file
/// that something else changed.
pub const OVER: &str = "opened/over";
/// The address a text is written to that becomes a new file, at the place
/// the person chose in the window to save in.
pub const NEW: &str = "opened/new";

/// Reads a path as a file this app may be handed: a file that is there,
/// of a kind the app's manifest lists. Says why when it is not.
pub fn read(path: &Path, manifest: &access::Manifest) -> Result<Handed, String> {
    let name = &manifest.name;
    let none = "That file is not there, or cannot be read.";
    let path = path.canonicalize().map_err(|_| none)?;
    let about = path.metadata().ok().filter(|about| about.is_file());
    let about = about.ok_or(none)?;
    let shown = path.file_name().and_then(|name| name.to_str());
    let shown = shown.ok_or("That file's name cannot be shown.")?;
    let lists = |kind: &&str| manifest.opens.iter().any(|opens| opens == kind);
    // A name that says nothing is looked into: what reads as text is text.
    let kind = match kind(&path) {
        Some(kind) => Some(kind),
        None if !lists(&TEXT) => None,
        None if about.len() > MOST => {
            return Err(format!(
                "{name} opens text of up to {} MB, and this file is larger.",
                MOST >> 20
            ));
        }
        None if reads_as_text(&path, about.len()) => Some(TEXT),
        None => {
            return Err(format!(
                "{name} opens text, and this file does not read as text."
            ));
        }
    };
    let kind = kind.filter(lists);
    let kind = kind.ok_or_else(|| format!("{name} does not open this kind of file."))?;
    let writes = fs::OpenOptions::new().write(true).open(&path).is_ok();
    Ok(Handed {
        name: shown.to_owned(),
        size: about.len(),
        edits: writes && manifest.edits.iter().any(|edits| edits == kind),
        path,
        kind,
    })
}

/// What a file was like when it was last read or written here: when it
/// was changed, and how long it is. A file that is no longer like that
/// was changed by something else.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(path: &Path) -> Stamp {
    let about = path.metadata().ok()?;
    Some((about.modified().ok()?, about.len()))
}

/// Why a file was not written.
#[derive(Debug, PartialEq, Eq)]
pub enum Kept {
    /// Something else changed the file since the app read it. Nothing was
    /// written: the person is asked first.
    Changed,
    Refused(String),
}

/// Writes `text` to the file an app was handed, in place of all that was
/// in it, and answers with its new length. Only a kind the app edits is
/// written, and only text. With `over` false a file that something else
/// changed since `seen` is left alone. The new text is written beside the
/// file and takes its place in one step, so a crash leaves the old file
/// or the new one and never half of each.
pub fn write(handed: &Handed, seen: &mut Stamp, text: &[u8], over: bool) -> Result<u64, Kept> {
    let refused = |why: &str| Kept::Refused(why.to_owned());
    if !handed.edits {
        return Err(refused(
            "This app may not change the file it was opened with.",
        ));
    }
    if text.len() as u64 > MOST || !self::text(text, true) {
        return Err(refused(
            "Only text is saved here, and no more than 10 MB of it.",
        ));
    }
    let failed = || refused("The file could not be written.");
    let path = &handed.path;
    let now = stamp(path);
    if !over && now != *seen {
        return Err(Kept::Changed);
    }
    let beside = path.with_file_name(format!(".{}.clbr-{}", handed.name, std::process::id()));
    let whole = || -> std::io::Result<()> {
        let mut file = fs::File::create(&beside)?;
        // The new file is the person's in the same way the old one was.
        if let Ok(about) = path.metadata() {
            file.set_permissions(fs::Permissions::from_mode(about.permissions().mode()))?;
        }
        file.write_all(text)?;
        file.sync_all()?;
        fs::rename(&beside, path)
    };
    if whole().is_err() {
        let _ = fs::remove_file(&beside);
        // Where nothing can be put beside the file it is written in place.
        fs::write(path, text).map_err(|_| failed())?;
    }
    *seen = stamp(path);
    Ok(text.len() as u64)
}

/// What the file this app holds was like when last read or written.
static SEEN: Mutex<Stamp> = Mutex::new(None);

/// The page read the file: from now on a change by something else shows.
pub fn seen() {
    if let (Some(handed), Ok(mut seen)) = (handed(), SEEN.lock()) {
        *seen = stamp(&handed.path);
    }
}

/// Writes the file this app holds. See [`write`].
pub fn save(text: &[u8], over: bool) -> Result<u64, Kept> {
    let none = || Kept::Refused("This app was not opened with a file.".to_owned());
    let handed = handed().ok_or_else(none)?;
    let mut seen = SEEN.lock().map_err(|_| none())?;
    write(&handed, &mut seen, text, over)
}

/// What this process holds: the file it was started with or the one the
/// person picked since, or why the one it was started with is not shown.
static GIVEN: Mutex<Option<Result<Handed, String>>> = Mutex::new(None);

/// Keeps a file for the app's page to ask for, in place of any before it.
pub fn hand(given: Result<Handed, String>) {
    if let Ok(mut kept) = GIVEN.lock() {
        *kept = Some(given);
    }
    if let Ok(mut seen) = SEEN.lock() {
        *seen = None;
    }
}

/// The file this app holds, if it holds one.
pub fn handed() -> Option<Handed> {
    GIVEN.lock().ok()?.as_ref()?.as_ref().ok().cloned()
}

/// Why the file this app was started with is not shown, if that is so.
pub fn trouble() -> Option<String> {
    GIVEN.lock().ok()?.as_ref()?.as_ref().err().cloned()
}

/// The kinds, as the system names them, that the window to pick a file
/// in shows for this app: what its manifest says it opens, and for text
/// every kind of text the system tells apart by name.
pub fn shown(manifest: &access::Manifest) -> Vec<&str> {
    let mut kinds: Vec<&str> = Vec::new();
    for opens in &manifest.opens {
        match opens == TEXT {
            true => kinds.extend(TEXTS),
            false => kinds.push(opens),
        }
    }
    kinds.dedup();
    kinds
}

/// A name the page gives for a file not saved yet, as the window to save
/// in may show it: a name and no folder, of a length a folder takes.
pub fn named(name: &str) -> Option<&str> {
    let plain = !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name
            .chars()
            .any(|letter| letter == '/' || letter.is_control());
    plain.then_some(name)
}

/// Writes `text` as a file at the place the person chose in the window to
/// save in, and answers with the file as this app now holds it. Only an
/// app that edits text makes one, and only of text, at a name that does
/// not say another kind. The person was asked by that window before a
/// file already there is written over.
pub fn make(place: &Path, text: &[u8], manifest: &access::Manifest) -> Result<Handed, String> {
    let name = &manifest.name;
    if !manifest.edits.iter().any(|edits| edits == TEXT) {
        return Err(format!("{name} does not save files."));
    }
    if kind(place).is_some_and(|kind| kind != TEXT) {
        return Err(format!(
            "{name} saves text, and that name says another kind of file."
        ));
    }
    let shown = place.file_name().and_then(|name| name.to_str());
    let shown = shown.ok_or("That file's name cannot be shown.")?;
    if place.is_dir() {
        return Err("That is a folder.".to_owned());
    }
    let new = Handed {
        path: place.to_owned(),
        name: shown.to_owned(),
        kind: TEXT,
        size: 0,
        edits: true,
    };
    match write(&new, &mut None, text, true) {
        Ok(_) => read(place, manifest),
        Err(Kept::Refused(why)) => Err(why),
        Err(Kept::Changed) => Err("The file could not be written.".to_owned()),
    }
}

/// The door's name on the session bus, its place there and its one call.
pub const NAME: &str = "dev.colibrium.Open";
pub const PATH: &str = "/dev/colibrium/Open";
pub const CALL: &str = "File";
const INTERFACE: &str = r#"<node><interface name="dev.colibrium.Open">
  <method name="File"><arg type="s" direction="in"/><arg type="s" direction="in"/></method>
</interface></node>"#;

/// The word after an app's name that starts it with a file.
pub const PART: &str = "open";

/// Checks what was asked at the door, and answers with the app and the
/// file to start it with: an app of the desktop's own, and a file of a
/// kind it lists.
pub fn asked(apps: &Apps, id: &str, path: &str) -> Result<(String, PathBuf), String> {
    let none = "No app of the desktop's own opens files under that name.";
    let root = apps.root(id).filter(|_| app::valid(id) && apps.ours(id));
    let manifest = access::manifest(&root.ok_or(none)?);
    if manifest.opens.is_empty() {
        return Err(none.to_owned());
    }
    let path = Path::new(path);
    if !path.is_absolute() {
        return Err("Name the file with every folder it lies in.".to_owned());
    }
    let file = read(path, &manifest)?;
    Ok((id.to_owned(), file.path))
}

/// Starts an app of the desktop's own with a file.
fn start(id: &str, file: &Path) -> Result<(), String> {
    let home = place::programs().ok_or("The desktop is not installed.")?;
    let started = std::process::Command::new(home.join("start-app"))
        .args([id, PART])
        .arg(file)
        .env("CLBR_HOME", &home)
        .spawn();
    let mut child = started.map_err(|_| "The desktop could not start that app.")?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Opens the door: from now on a program can ask for a file to be opened
/// in one of the desktop's own apps. The door has a line to the bus of
/// its own, with nothing else of the desktop's on it, so a program let
/// through to the door is let through to nothing more.
pub fn listen(apps: Apps) {
    let closed = |why: &dyn std::fmt::Display| eprintln!("files: the door is not open: {why}");
    let session = gio::BusType::Session;
    let address = match gio::dbus_address_get_for_bus_sync(session, gio::Cancellable::NONE) {
        Ok(address) => address,
        Err(why) => return closed(&why),
    };
    let flags = gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
        | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION;
    let line = gio::DBusConnection::for_address_sync(
        &address,
        flags,
        None::<&gio::DBusAuthObserver>,
        gio::Cancellable::NONE,
    );
    let line = match line {
        Ok(line) => line,
        Err(why) => return closed(&why),
    };
    let node = gio::DBusNodeInfo::for_xml(INTERFACE).expect("expected a valid interface");
    let interface = node
        .lookup_interface(NAME)
        .expect("expected the interface just described");
    let registered = line
        .register_object(PATH, &interface)
        .method_call(move |_, _, _, _, method, input, reply| {
            let asking = input.get::<(String, String)>().filter(|_| method == CALL);
            let Some((id, path)) = asking else {
                return reply.return_error(gio::IOErrorEnum::NotSupported, "No such call.");
            };
            let opened = asked(&apps, &id, &path).and_then(|(id, file)| start(&id, &file));
            match opened {
                Ok(()) => reply.return_value(None),
                Err(why) => reply.return_error(gio::IOErrorEnum::InvalidArgument, &why),
            }
        })
        .build();
    if let Err(why) = registered {
        return closed(&why);
    }
    let lost = |_: gio::DBusConnection, _: &str| eprintln!("files: the door's name was lost.");
    let none = gio::BusNameOwnerFlags::NONE;
    gio::bus_own_name_on_connection(&line, NAME, none, |_, _| {}, lost);
    // The line lasts as long as the host does.
    std::mem::forget(line);
}

/// What stands in the system's list of programs for an app that opens
/// files, so that the file manager and `xdg-open` find it: a file for
/// `/usr/share/applications`, by its name. It is not shown in a list of
/// programs: the app is in the launcher already.
pub fn entry(id: &str, manifest: &access::Manifest, programs: &Path) -> Option<(String, String)> {
    if manifest.opens.is_empty() || !app::valid(id) {
        return None;
    }
    // A name is one line, and a line here ends an entry.
    let name: String = manifest.name.chars().filter(|c| !c.is_control()).collect();
    let kinds: String = called(&manifest.opens)
        .iter()
        .map(|kind| format!("{kind};"))
        .collect();
    let run = programs.join("open-file");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={} {id} %f\n\
         NoDisplay=true\nTerminal=false\nMimeType={kinds}\n",
        run.display()
    );
    Some((file(id), text))
}

/// The kinds an app lists, as the system's list of programs calls them:
/// text is many kinds there.
fn called(opens: &[String]) -> Vec<&str> {
    let mut kinds = Vec::new();
    for kind in opens {
        match kind.as_str() {
            TEXT => kinds.extend(TEXTS),
            kind => kinds.push(kind),
        }
    }
    kinds
}

/// The name of an app's file in the system's list of programs.
pub fn file(id: &str) -> String {
    format!("dev.colibrium.{id}.desktop")
}

/// Which app opens each kind when the person has not chosen: a file for
/// `/usr/share/applications/mimeapps.list`. The first app to list a kind
/// has it. Without this the system picks any program that says it can.
pub fn defaults(apps: &[(String, access::Manifest)]) -> String {
    let mut lines = Vec::new();
    let kinds = KINDS.iter().map(|(_, kind)| *kind).chain(TEXTS);
    for kind in kinds {
        let lists = |manifest: &access::Manifest| called(&manifest.opens).contains(&kind);
        let first = apps
            .iter()
            .find(|(id, manifest)| app::valid(id) && lists(manifest));
        let line = first.map(|(id, _)| format!("{kind}={}\n", file(id)));
        if let Some(line) = line.filter(|line| !lines.contains(line)) {
            lines.push(line);
        }
    }
    format!("[Default Applications]\n{}", lines.concat())
}

/// One more line for that file. A folder is not a file an app is handed:
/// it opens in the file manager that is installed, the first of these
/// that is.
pub fn managed() -> String {
    format!("inode/directory={};\n", MANAGERS.join(";"))
}

/// The file managers a folder opens in, by the names of their files in
/// the system's list of programs. Flea is first: it is the one the window
/// to pick a file in is taken from, where it is installed. The others are
/// the ones Arch Linux has. Without this line a folder opens in whatever
/// program says it can show one, which may be an editor or a music player.
const MANAGERS: [&str; 6] = [
    "com.thisisgm.flea.desktop",
    "org.gnome.Nautilus.desktop",
    "org.kde.dolphin.desktop",
    "thunar.desktop",
    "nemo.desktop",
    "pcmanfm.desktop",
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folders(name: &str) -> (PathBuf, Apps) {
        let dir = std::env::temp_dir().join(format!("clbr-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (ours, theirs) = (dir.join("ours"), dir.join("theirs"));
        let app = |root: &Path, id: &str, manifest: &str| {
            fs::create_dir_all(root.join(id)).unwrap();
            fs::write(root.join(id).join("app.json"), manifest).unwrap();
            fs::write(root.join(id).join("index.html"), "").unwrap();
        };
        let shows = r#"{"name":"Preview","opens":["image/png","application/pdf","made/up",7]}"#;
        app(&ours, "preview", shows);
        app(&ours, "system", r#"{"name":"System"}"#);
        app(&theirs, "grabber", shows);
        let edits =
            r#"{"name":"Editor","opens":["text/plain"],"edits":["text/plain","image/png"]}"#;
        app(&ours, "editor", edits);
        fs::create_dir_all(dir.join("files")).unwrap();
        for file in ["a.png", "B.PDF", "notes.txt", "photo.jpg", "bare"] {
            fs::write(dir.join("files").join(file), "x").unwrap();
        }
        (dir.clone(), Apps::new(ours, Some(theirs)))
    }

    #[test]
    fn a_kind_is_read_from_the_ending_of_a_name() {
        assert_eq!(kind(Path::new("/a/b.png")), Some("image/png"));
        assert_eq!(kind(Path::new("/a/B.JPEG")), Some("image/jpeg"));
        assert_eq!(kind(Path::new("x.tar.pdf")), Some("application/pdf"));
        for none in ["/a/b", "/a/.png", "notes.txt", "run.sh", "page.html"] {
            assert_eq!(kind(Path::new(none)), None, "{none}");
        }
        assert!(known("image/svg+xml") && !known("text/html") && !known("image/*"));
        // Every kind the desktop knows is one a page can be handed without
        // it becoming a page: nothing here is HTML or a script.
        assert!(
            KINDS
                .iter()
                .all(|(_, kind)| kind.starts_with("image/") || *kind == "application/pdf")
        );
    }

    #[test]
    fn an_app_is_handed_only_a_kind_it_lists() {
        let (dir, apps) = folders("read");
        let manifest = access::manifest(&apps.root("preview").unwrap());
        assert_eq!(manifest.opens, ["image/png", "application/pdf"]);
        let files = dir.join("files").canonicalize().unwrap();
        let handed = read(&files.join("a.png"), &manifest).unwrap();
        assert_eq!(
            (handed.name.as_str(), handed.kind, handed.size),
            ("a.png", "image/png", 1)
        );
        assert_eq!(handed.path, files.join("a.png"));
        // The page hears the name and not the folders.
        let said = handed.said().to_string();
        assert!(
            said.contains("\"a.png\"") && !said.contains("files"),
            "{said}"
        );
        assert_eq!(
            read(&files.join("B.PDF"), &manifest).unwrap().kind,
            "application/pdf"
        );
        // A link is followed, and what it leads to is what is judged.
        std::os::unix::fs::symlink(files.join("notes.txt"), files.join("link.png")).unwrap();
        for not in ["photo.jpg", "notes.txt", "bare", "none.png", "link.png", ""] {
            assert!(read(&files.join(not), &manifest).is_err(), "{not}");
        }
        assert!(read(&files, &manifest).is_err());
        let why = read(&files.join("photo.jpg"), &manifest).unwrap_err();
        assert_eq!(why, "Preview does not open this kind of file.");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_door_opens_only_for_the_desktops_own_apps() {
        let (dir, apps) = folders("door");
        let files = dir.join("files").canonicalize().unwrap();
        let png = files.join("a.png");
        let png = png.to_str().unwrap();
        assert_eq!(
            asked(&apps, "preview", png),
            Ok(("preview".into(), files.join("a.png")))
        );
        // An app the person installed is not started with a file, whatever
        // it lists. Nor is an app that lists nothing, or a name that is none.
        for not in ["grabber", "system", "none", "", "../preview", "Preview"] {
            assert!(asked(&apps, not, png).is_err(), "{not}");
        }
        let odd = [
            "files/a.png".to_owned(),
            "a.png".to_owned(),
            String::new(),
            files.join("notes.txt").display().to_string(),
            files.join("none.png").display().to_string(),
            "/etc/passwd".to_owned(),
        ];
        for not in odd {
            assert!(asked(&apps, "preview", &not).is_err(), "{not}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// The files in `packaging/applications` are what the desktop's apps
    /// say they open, and nothing written by hand. Run the tests with
    /// `CLBR_WRITE_ENTRIES=1` to write them again after an app changed.
    #[test]
    fn a_folder_opens_in_a_file_manager_and_in_no_app() {
        let line = managed();
        assert!(line.starts_with("inode/directory=com.thisisgm.flea.desktop;"));
        assert!(line.ends_with(".desktop;\n"));
        // None of the desktop's own apps is handed a folder.
        assert!(!line.contains("dev.colibrium."));
        let kept = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/applications/mimeapps.list"),
        );
        assert!(kept.unwrap().ends_with(&line));
    }

    #[test]
    fn the_packaged_entries_are_what_the_apps_say() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let all = access::installed(&Apps::new(here.join("apps"), None));
        let programs = Path::new("/usr/lib/colibrium");
        let entries = all.iter().filter_map(|(id, app)| entry(id, app, programs));
        let mut made: Vec<(String, String)> = entries.collect();
        made.push(("mimeapps.list".to_owned(), defaults(&all) + &managed()));
        made.sort();
        let folder = here.join("packaging/applications");
        if std::env::var_os("CLBR_WRITE_ENTRIES").is_some() {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            for (name, text) in &made {
                fs::write(folder.join(name), text).unwrap();
            }
        }
        let listed = fs::read_dir(&folder).into_iter().flatten().flatten();
        let mut kept: Vec<(String, String)> = listed
            .map(|file| {
                let name = file.file_name().to_string_lossy().into_owned();
                (name, fs::read_to_string(file.path()).unwrap())
            })
            .collect();
        kept.sort();
        assert_eq!(kept, made, "run the tests with CLBR_WRITE_ENTRIES=1");
    }

    #[test]
    fn the_systems_list_names_an_app_for_each_kind_it_opens() {
        let (dir, apps) = folders("entry");
        let preview = access::manifest(&apps.root("preview").unwrap());
        let (name, text) = entry("preview", &preview, Path::new("/usr/lib/colibrium")).unwrap();
        assert_eq!(name, "dev.colibrium.preview.desktop");
        assert!(
            text.contains("\nExec=/usr/lib/colibrium/open-file preview %f\n"),
            "{text}"
        );
        assert!(
            text.contains("\nMimeType=image/png;application/pdf;\n"),
            "{text}"
        );
        assert!(text.contains("\nName=Preview\n") && text.contains("\nNoDisplay=true\n"));
        let system = access::manifest(&apps.root("system").unwrap());
        assert!(entry("system", &system, Path::new("/usr/lib/colibrium")).is_none());
        let all = vec![
            ("system".to_owned(), system),
            ("preview".to_owned(), preview),
        ];
        assert_eq!(
            defaults(&all),
            "[Default Applications]\nimage/png=dev.colibrium.preview.desktop\n\
             application/pdf=dev.colibrium.preview.desktop\n"
        );
        assert_eq!(defaults(&[]), "[Default Applications]\n");
        // Text is many kinds to the system, and it is told each of them.
        let editor = access::manifest(&apps.root("editor").unwrap());
        let (_, text) = entry("editor", &editor, Path::new("/usr/lib/colibrium")).unwrap();
        for kind in [
            "text/plain;",
            "text/markdown;",
            "application/json;",
            "text/x-python;",
        ] {
            assert!(text.contains(kind), "{kind}");
        }
        assert!(!text.contains("text/html") && !text.contains("image/"));
        let preview = access::manifest(&apps.root("preview").unwrap());
        let both = defaults(&[
            ("preview".to_owned(), preview),
            ("editor".to_owned(), editor),
        ]);
        assert_eq!(
            both.matches("=dev.colibrium.editor.desktop").count(),
            TEXTS.len()
        );
        assert_eq!(both.matches("=dev.colibrium.preview.desktop").count(), 2);
        let mut kinds = TEXTS.to_vec();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds.len(), TEXTS.len());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn text_is_told_by_its_bytes() {
        assert!(text(b"", true));
        assert!(text(
            "h\u{e9}llo\n\tw\u{f6}rld\r\n\u{1b}[0m".as_bytes(),
            true
        ));
        assert!(!text(b"a\0b", true));
        assert!(!text(&[0xff, 0xfe, b'a'], true));
        assert!(!text(&[b'a', 0x80, b'b'], false));
        // The start of a longer file may end in the middle of a letter.
        let cut = &"\u{e9}".as_bytes()[..1];
        assert!(text(cut, false) && !text(cut, true));
    }

    #[test]
    fn an_app_that_lists_text_is_handed_text_whatever_its_name() {
        let (dir, apps) = folders("text");
        let editor = access::manifest(&apps.root("editor").unwrap());
        assert_eq!(editor.opens, [TEXT]);
        // Only text is written back, and only a kind the app opens.
        assert_eq!(editor.edits, [TEXT]);
        let files = dir.join("files").canonicalize().unwrap();
        fs::write(files.join("Makefile"), "all:\n\ttrue\n").unwrap();
        fs::write(files.join(".bashrc"), "").unwrap();
        fs::write(files.join("data"), b"\x7fELF\0\0").unwrap();
        for file in ["notes.txt", "bare", "Makefile", ".bashrc"] {
            let handed = read(&files.join(file), &editor).unwrap();
            assert_eq!((handed.kind, handed.edits), (TEXT, true), "{file}");
        }
        assert!(read(&files.join("notes.txt"), &editor).unwrap().said()["edits"] == true);
        // A picture is not text to it, by its name, and neither is what does not read as text.
        for not in ["a.png", "data", "none"] {
            assert!(read(&files.join(not), &editor).is_err(), "{not}");
        }
        let why = read(&files.join("data"), &editor).unwrap_err();
        assert_eq!(
            why,
            "Editor opens text, and this file does not read as text."
        );
        let why = read(&files.join("a.png"), &editor).unwrap_err();
        assert_eq!(why, "Editor does not open this kind of file.");
        // A file the person may not write is shown and not written back.
        let kept = files.join("kept.txt");
        fs::write(&kept, "x").unwrap();
        fs::set_permissions(&kept, fs::Permissions::from_mode(0o400)).unwrap();
        assert!(!read(&kept, &editor).unwrap().edits);
        // Too much text is refused with the reason.
        let long = files.join("long.txt");
        fs::File::create(&long).unwrap().set_len(MOST + 1).unwrap();
        let why = read(&long, &editor).unwrap_err();
        assert_eq!(
            why,
            "Editor opens text of up to 10 MB, and this file is larger."
        );
        // An app that lists no text is handed none, and never writes back.
        let preview = access::manifest(&apps.root("preview").unwrap());
        assert!(preview.edits.is_empty());
        assert!(read(&files.join("notes.txt"), &preview).is_err());
        assert!(!read(&files.join("a.png"), &preview).unwrap().edits);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_file_is_made_of_text_where_the_person_said_and_by_an_app_that_edits() {
        let (dir, apps) = folders("make");
        let editor = access::manifest(&apps.root("editor").unwrap());
        let preview = access::manifest(&apps.root("preview").unwrap());
        let files = dir.join("files").canonicalize().unwrap();
        let place = files.join("new note.md");
        let made = make(&place, "first\n".as_bytes(), &editor).unwrap();
        assert_eq!(fs::read_to_string(&place).unwrap(), "first\n");
        assert_eq!(
            (made.name.as_str(), made.kind, made.size),
            ("new note.md", TEXT, 6)
        );
        assert!(made.edits && made.path == place);
        // The page is told its name and nothing of where it lies.
        assert!(!made.said().to_string().contains("files"));
        // A file there already is written over: the window asked first.
        assert_eq!(make(&place, b"second", &editor).unwrap().size, 6);
        assert_eq!(fs::read_to_string(&place).unwrap(), "second");
        // A text with nothing in it yet is a file too.
        let empty = files.join("empty");
        assert_eq!(make(&empty, b"", &editor).unwrap().size, 0);
        // An app that only shows files makes none.
        let none = files.join("none.txt");
        assert!(
            make(&none, b"x", &preview)
                .unwrap_err()
                .contains("does not save")
        );
        // A name that says a picture, what is not text, a folder, and a
        // folder that is not there: nothing is made.
        let picture = files.join("drawn.png");
        assert!(
            make(&picture, b"x", &editor)
                .unwrap_err()
                .contains("another kind")
        );
        assert!(make(&none, b"a\0b", &editor).is_err());
        assert!(make(&files, b"x", &editor).is_err());
        assert!(make(&files.join("gone").join("a.txt"), b"x", &editor).is_err());
        assert!(!none.exists() && !picture.exists());
        let left = fs::read_dir(&files).unwrap().flatten();
        let left: Vec<String> = left
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.iter().all(|name| !name.contains("clbr-")), "{left:?}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_name_to_offer_is_a_name_and_no_folder() {
        for name in ["notes.md", "a b.txt", ".env", "naïve"] {
            assert_eq!(named(name), Some(name));
        }
        let long = "a".repeat(201);
        for not in [
            "",
            ".",
            "..",
            "a/b",
            "/etc/passwd",
            "../x",
            "a\nb",
            long.as_str(),
        ] {
            assert_eq!(named(not), None, "{not:?}");
        }
    }

    #[test]
    fn the_window_to_pick_in_shows_what_the_app_opens() {
        let (dir, apps) = folders("shown");
        let preview = access::manifest(&apps.root("preview").unwrap());
        assert_eq!(shown(&preview), ["image/png", "application/pdf"]);
        let editor = access::manifest(&apps.root("editor").unwrap());
        let text = shown(&editor);
        assert_eq!(text.len(), TEXTS.len());
        assert!(text.contains(&"text/markdown") && text.contains(&"application/json"));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_is_written_back_whole_and_only_by_an_app_that_edits_it() {
        let (dir, apps) = folders("write");
        let editor = access::manifest(&apps.root("editor").unwrap());
        let files = dir.join("files").canonicalize().unwrap();
        let path = files.join("notes.txt");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let handed = read(&path, &editor).unwrap();
        let mut seen = stamp(&path);
        assert_eq!(
            write(&handed, &mut seen, "new text\n".as_bytes(), false),
            Ok(9)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "new text\n");
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        // Nothing is left beside it.
        let left = fs::read_dir(&files).unwrap().flatten();
        let left: Vec<String> = left
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(left.iter().all(|name| !name.contains("clbr-")), "{left:?}");
        // It can be written again, since what was seen is what was written.
        assert_eq!(write(&handed, &mut seen, b"", false), Ok(0));
        // Something else changed it: nothing is written until the person says so.
        fs::write(&path, "theirs, and longer").unwrap();
        assert_eq!(
            write(&handed, &mut seen, b"mine", false),
            Err(Kept::Changed)
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs, and longer");
        assert_eq!(write(&handed, &mut seen, b"mine", true), Ok(4));
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
        // What is not text is not written, and neither is too much of it.
        let long = vec![b'a'; MOST as usize + 1];
        for not in [&b"a\0b"[..], &[0xff, 0xfe][..], &long[..]] {
            assert!(matches!(
                write(&handed, &mut seen, not, true),
                Err(Kept::Refused(_))
            ));
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
        // An app that only shows a file never writes it.
        let shown = Handed {
            edits: false,
            ..handed.clone()
        };
        assert!(matches!(
            write(&shown, &mut seen, b"x", true),
            Err(Kept::Refused(_))
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
        fs::remove_dir_all(dir).unwrap();
    }
}
