//! Installing an app the person asks for from a repository on GitHub.
//!
//! What comes from the repository is data. A tagged release is downloaded,
//! its archive is read here, byte by byte, and nothing in it is run or
//! built. Only plain files and folders are taken: an archive that holds a
//! link, a device or a path that leads out of the app is refused whole.
//! `app.json` is read and checked before the person is asked anything, and
//! the app is put in place only after they answered.
use crate::{access, app};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// The only site apps are installed from.
pub const SITE: &str = "github.com";
/// The file a release may hold with the app as it runs. Without it the
/// app is the repository's files at the release's tag.
pub const PACKED: &str = "app.tar.gz";
/// The most that is downloaded for one app, and the most it may hold
/// unpacked, in bytes and in files.
pub const DOWNLOAD: u64 = 32 * 1024 * 1024;
pub const MOST: Most = Most {
    bytes: 64 * 1024 * 1024,
    files: 4000,
};

/// A repository, and the release asked for if one was named.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub owner: String,
    pub repo: String,
    pub tag: Option<String>,
}

/// What GitHub lets a person or an organization be called.
fn owner(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    (1..=39).contains(&name.len())
        && name.bytes().all(plain)
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// What GitHub lets a repository be called.
fn repo(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    (1..=100).contains(&name.len()) && name.bytes().all(plain) && name != "." && name != ".."
}

/// The name of a release that this desktop takes: one that needs no
/// care in an address or a file's name.
pub fn tag(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+');
    (1..=60).contains(&name.len())
        && name.bytes().all(plain)
        && !name.starts_with(['-', '.'])
        && !name.contains("..")
}

/// Reads `github.com/<owner>/<repo>`, with `https://` before it or not,
/// and `@<release>` after it or not.
pub fn source(said: &str) -> Option<Source> {
    let said = said.trim();
    let said = said.strip_prefix("https://").unwrap_or(said);
    let rest = said.strip_prefix(SITE)?.strip_prefix('/')?;
    let (rest, asked) = match rest.split_once('@') {
        Some((rest, asked)) => (rest, Some(asked)),
        None => (rest, None),
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (person, name) = rest.split_once('/')?;
    let name = name.strip_suffix(".git").unwrap_or(name);
    if !owner(person) || !repo(name) || asked.is_some_and(|asked| !tag(asked)) {
        return None;
    }
    Some(Source {
        owner: person.to_owned(),
        repo: name.to_owned(),
        tag: asked.map(str::to_owned),
    })
}

impl Source {
    /// Where it came from, as the person is told and as it is written down.
    pub fn from(&self) -> String {
        format!("{SITE}/{}/{}", self.owner, self.repo)
    }

    /// The name the app is installed under: who made it, then what it is
    /// called there. It is part of the app's address on the session's bus,
    /// so it starts with a letter.
    pub fn id(&self) -> String {
        let plain = |c: char| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9') => c,
            _ => '-',
        };
        let id: String = format!("{}-{}", self.owner, self.repo)
            .chars()
            .map(plain)
            .collect();
        match id.starts_with(|c: char| c.is_ascii_digit()) {
            true => format!("app-{id}"),
            false => id,
        }
    }

    /// The address that leads to the newest release.
    pub fn newest(&self) -> String {
        format!("https://{}/releases/latest", self.from())
    }

    /// The app as its maker packed it for this release, if they did.
    pub fn packed(&self, tag: &str) -> String {
        format!("https://{}/releases/download/{tag}/{PACKED}", self.from())
    }

    /// The repository's files at this release.
    pub fn files(&self, tag: &str) -> String {
        format!("https://{}/archive/refs/tags/{tag}.tar.gz", self.from())
    }

    /// The release an address leads to, when GitHub answers the address
    /// of the newest one by sending on to it.
    pub fn sent_to(&self, address: &str) -> Option<String> {
        let start = format!("https://{}/releases/tag/", self.from());
        let name = address.trim().strip_prefix(&start)?;
        tag(name).then(|| name.to_owned())
    }
}

/// How much an archive may hold.
#[derive(Clone, Copy, Debug)]
pub struct Most {
    pub bytes: u64,
    pub files: usize,
}

/// One file of an app: where it goes inside the app's folder, and what is in it.
#[derive(Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub data: Vec<u8>,
}

const BLOCK: usize = 512;
/// How deep a file may lie, and how long one name on the way may be.
const DEEP: usize = 16;
const NAME: usize = 200;

/// Text in a header's field, up to its first zero byte.
fn text(field: &[u8]) -> Option<&str> {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    std::str::from_utf8(&field[..end]).ok()
}

/// A number in a header's field: digits in base eight, with spaces around.
fn number(field: &[u8]) -> Option<u64> {
    let digits = text(field)?.trim_matches([' ', '\0']);
    match digits.is_empty() {
        true => Some(0),
        false => u64::from_str_radix(digits, 8).ok(),
    }
}

/// A path inside the app, name by name. `None` for one that leads out of
/// it, starts at the root, or holds a name no app needs.
fn inside(path: &str) -> Option<Vec<&str>> {
    if path.starts_with('/') {
        return None;
    }
    let names: Vec<&str> = path
        .split('/')
        .filter(|name| !name.is_empty() && *name != ".")
        .collect();
    let plain = |name: &&str| {
        *name != ".." && name.len() <= NAME && !name.chars().any(|c| c.is_control() || c == '\\')
    };
    (names.len() <= DEEP && names.iter().all(plain)).then_some(names)
}

/// The path a longer header gives for the entry after it: `path=` in the
/// newer kind of header, written as "<length> path=<value>\n".
fn longer(records: &[u8]) -> Option<String> {
    let mut rest = records;
    let mut found = None;
    while !rest.is_empty() {
        let space = rest.iter().position(|b| *b == b' ')?;
        let length: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        let record = rest.get(space + 1..length)?;
        if let Some(value) = record.strip_prefix(b"path=") {
            let value = value.strip_suffix(b"\n").unwrap_or(value);
            found = Some(String::from_utf8(value.to_vec()).ok()?);
        }
        rest = &rest[length..];
    }
    found
}

/// Reads an archive, a tar file already unpacked from its gzip, into the
/// files it holds. It is refused whole, with the reason, if it holds
/// anything but plain files and folders, a path that leads out of the
/// app, the same file twice, or more than `most`.
pub fn unpack(mut archive: impl Read, most: Most) -> Result<Vec<File>, String> {
    let short = |_: io::Error| "The download is cut short or is not an archive.".to_owned();
    let mut files: Vec<File> = Vec::new();
    let mut held = 0u64;
    // A path too long for one header comes in a header of its own before it.
    let mut named: Option<String> = None;
    loop {
        let mut head = [0u8; BLOCK];
        // An archive ends with an empty block. One that stops before it
        // was cut short, and may be missing files.
        archive.read_exact(&mut head).map_err(short)?;
        if head.iter().all(|b| *b == 0) {
            break;
        }
        // Every header carries the sum of its own bytes, counted with the
        // sum's field as spaces. Anything else is not an archive.
        let sum: u64 = head
            .iter()
            .enumerate()
            .map(|(at, b)| {
                if (148..156).contains(&at) {
                    32
                } else {
                    u64::from(*b)
                }
            })
            .sum();
        if number(&head[148..156]) != Some(sum) {
            return Err("The download is not an archive of files.".to_owned());
        }
        let size = number(&head[124..136]).ok_or("The archive holds a file too large to take.")?;
        let kind = head[156];
        let mut data = Vec::new();
        let padded = size.div_ceil(BLOCK as u64) * BLOCK as u64;
        // Everything an entry holds counts, read or passed over.
        held += size;
        if held > most.bytes {
            return Err(format!(
                "The app is larger than {} MB unpacked.",
                most.bytes / 1024 / 1024
            ));
        }
        if matches!(kind, b'0' | 0 | b'x' | b'L') {
            data.resize(size as usize, 0);
            archive.read_exact(&mut data).map_err(short)?;
            let mut rest = vec![0u8; (padded - size) as usize];
            archive.read_exact(&mut rest).map_err(short)?;
        }
        let path = || -> Option<String> {
            let name = text(&head[0..100])?;
            // The newer kind of header keeps the start of a long path apart.
            let before = match &head[257..262] == b"ustar" {
                true => text(&head[345..500])?,
                false => "",
            };
            Some(match before.is_empty() {
                true => name.to_owned(),
                false => format!("{before}/{name}"),
            })
        };
        match kind {
            // Words about the whole archive, such as the commit it was made from.
            b'g' => {
                io::copy(&mut archive.by_ref().take(padded), &mut io::sink()).map_err(short)?;
            }
            b'x' => named = longer(&data).or(named),
            b'L' => named = text(&data).map(str::to_owned),
            b'5' => {
                let path = named.take().or_else(path);
                let fits = path.as_deref().and_then(inside).is_some();
                if !fits || size != 0 {
                    return Err("The archive holds a folder outside the app.".to_owned());
                }
            }
            b'0' | 0 => {
                let path = named.take().or_else(path);
                let names = path
                    .as_deref()
                    .and_then(inside)
                    .filter(|names| !names.is_empty());
                let Some(names) = names else {
                    return Err("The archive holds a file outside the app.".to_owned());
                };
                let path = names.join("/");
                if files.iter().any(|file| file.path == path) {
                    return Err(format!("The archive holds {path} twice."));
                }
                if files.len() >= most.files {
                    return Err(format!("The app holds more than {} files.", most.files));
                }
                files.push(File { path, data });
            }
            _ => {
                return Err(
                    "The archive holds a link or a device. An app is plain files and folders."
                        .to_owned(),
                );
            }
        }
    }
    Ok(files)
}

/// The app's own files, from what an archive held. A repository's files
/// come inside one folder named after the release: that folder is left
/// out. `app.json` has to be at the top.
pub fn rooted(files: Vec<File>) -> Result<Vec<File>, String> {
    let top = |file: &File| file.path == MANIFEST;
    if files.iter().any(top) {
        return Ok(files);
    }
    let first = |file: &File| file.path.split_once('/').map(|(first, _)| first.to_owned());
    let folder = files.first().and_then(first);
    let within = |file: &File| first(file) == folder;
    let inner = |file: File| -> File {
        let path = file.path.split_once('/').map(|(_, rest)| rest.to_owned());
        File {
            path: path.unwrap_or_default(),
            data: file.data,
        }
    };
    match folder.is_some() && files.iter().all(within) {
        true => {
            let files: Vec<File> = files.into_iter().map(inner).collect();
            match files.iter().any(top) {
                true => Ok(files),
                false => Err(none()),
            }
        }
        false => Err(none()),
    }
}

const MANIFEST: &str = "app.json";
const PAGE: &str = "index.html";

fn none() -> String {
    format!("It has no {MANIFEST} at its top, so it is not an app for Colibrium.")
}

/// How long an app's name may be, in characters.
const CALLED: usize = 40;

/// What was found out about an app before the person is asked.
#[derive(Debug, PartialEq)]
pub struct Checked {
    /// What the app calls itself.
    pub name: String,
    /// What it lists under `access` that this desktop does not know. It
    /// will be refused each of these when it asks.
    pub unknown: Vec<String>,
}

/// Checks the files of an app as data: that `app.json` says what the
/// desktop needs to know, and that the app is one a person may install.
pub fn check(files: &[File]) -> Result<Checked, String> {
    let find = |path: &str| files.iter().find(|file| file.path == path);
    let manifest = find(MANIFEST).ok_or_else(none)?;
    let manifest: Value = serde_json::from_slice(&manifest.data)
        .ok()
        .filter(Value::is_object)
        .ok_or(format!("Its {MANIFEST} cannot be read."))?;
    // A website shown as an app runs with the whole network and can look
    // like any site. A person makes one for themselves, of an address they
    // typed. One that comes from someone else is not installed yet.
    if manifest.get("site").is_some() {
        return Err(format!(
            "Its {MANIFEST} names a website to show as the app. \
             An app that is a website is made on this computer, not installed."
        ));
    }
    // A command shown as an app runs what it names as the person does in a
    // terminal. Only they make one, of a command they typed and can read.
    if manifest.get("command").is_some() {
        return Err(format!(
            "Its {MANIFEST} names a terminal command to run as the app. \
             An app that is a command is made on this computer, not installed."
        ));
    }
    if let Some(entry) = manifest.get("backend") {
        let script =
            access::backend(entry).ok_or("A backend must name a local JavaScript module.")?;
        if find(&script).is_none() {
            return Err(format!("The backend module {script} is missing."));
        }
    } else if find(PAGE).is_none() {
        return Err(format!("It has no {PAGE}, the page an app starts with."));
    }
    let name = manifest["name"].as_str().map(str::trim).unwrap_or_default();
    let fits = (1..=CALLED).contains(&name.chars().count());
    if !fits || name.chars().any(char::is_control) {
        return Err(format!(
            "Its {MANIFEST} has to give a name of at most {CALLED} characters."
        ));
    }
    // A strip along the screen, the corner for notifications and the sign
    // over everything are the desktop's own. So is what hangs from the bar
    // and dims the screen.
    let surface = manifest["surface"].as_str().unwrap_or("tile");
    let own = !matches!(surface, "tile" | "panel") || manifest["under"] == "bar";
    if own {
        return Err(format!(
            "It asks to show as {}, which only the desktop's own apps do. \
             An installed app shows as a tile, a panel or an item in the bar.",
            match manifest["under"] == "bar" {
                true => "a panel under the bar",
                false => surface,
            }
        ));
    }
    if let Some(tab) = manifest.get("sidebar") {
        let Some(access::Sidebar::Page(page)) = access::sidebar(tab) else {
            return Err("A sidebar tab must open a local HTML page. Only the desktop can provide native components.".into());
        };
        if find(&page).is_none() {
            return Err(format!("The sidebar page {page} is missing."));
        }
    }
    let listed = manifest["access"].as_array().into_iter().flatten();
    let listed = listed.filter_map(Value::as_str);
    let left_out = |kind: &&str| {
        access::words(kind).is_none()
            || access::kept_to(kind).is_some()
            || *kind == access::NETWORK
            || *kind == access::ITEM
            || *kind == access::SIDEBAR
            || *kind == access::BACKEND
    };
    let unknown = listed.filter(left_out).map(str::to_owned).collect();
    Ok(Checked {
        name: name.to_owned(),
        unknown,
    })
}

/// Writes an app's files into a new folder. Every file is the person's to
/// read and nobody's to run.
pub fn lay(folder: &Path, files: &[File]) -> io::Result<()> {
    let make = |folder: &Path| {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(folder)
    };
    make(folder)?;
    for file in files {
        let path = folder.join(&file.path);
        if let Some(parent) = path.parent() {
            make(parent)?;
        }
        let mut options = fs::OpenOptions::new();
        let mut to = options
            .write(true)
            .create_new(true)
            .mode(0o644)
            .open(&path)?;
        io::Write::write_all(&mut to, &file.data)?;
    }
    Ok(())
}

/// What is written down about one installed app.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    /// The app's folder name.
    pub id: String,
    /// Where it came from: `github.com/<owner>/<repo>`.
    pub from: String,
    /// The release that is installed.
    pub version: String,
}

/// The list of what the person installed and where each came from: one
/// small file for each app, beside the folder of apps.
pub struct Records(PathBuf);

impl Records {
    pub fn new(dir: PathBuf) -> Records {
        Records(dir)
    }

    /// Where the desktop keeps the list for this person.
    pub fn user() -> Option<Records> {
        Some(Records(crate::place::data("installed")?))
    }

    fn file(&self, id: &str) -> PathBuf {
        self.0.join(format!("{id}.json"))
    }

    pub fn get(&self, id: &str) -> Option<Record> {
        if !app::valid(id) {
            return None;
        }
        let text = fs::read_to_string(self.file(id)).ok()?;
        let file: Value = serde_json::from_str(&text).ok()?;
        Some(Record {
            id: id.to_owned(),
            from: file["from"].as_str()?.to_owned(),
            version: file["version"].as_str()?.to_owned(),
        })
    }

    pub fn set(&self, record: &Record) -> io::Result<()> {
        if !app::valid(&record.id) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(&self.0)?;
        // Replaced in one step, so a reader never sees half of it.
        let draft = self
            .0
            .join(format!(".{}.{}", record.id, std::process::id()));
        let file = json!({ "from": record.from, "version": record.version });
        fs::write(&draft, file.to_string())?;
        fs::rename(draft, self.file(&record.id))
    }

    pub fn forget(&self, id: &str) -> io::Result<()> {
        match fs::remove_file(self.file(id)) {
            Err(gone) if gone.kind() != io::ErrorKind::NotFound => Err(gone),
            _ => Ok(()),
        }
    }

    /// Every app written down, in the order of their names.
    pub fn all(&self) -> Vec<Record> {
        let entries = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut ids: Vec<String> = entries
            .filter_map(|entry| {
                Some(
                    entry
                        .file_name()
                        .to_str()?
                        .strip_suffix(".json")?
                        .to_owned(),
                )
            })
            .collect();
        ids.sort();
        ids.iter().filter_map(|id| self.get(id)).collect()
    }

    /// The app the person means: by its name here, or by where it came from.
    pub fn named(&self, said: &str) -> Option<Record> {
        match source(said) {
            // GitHub takes a name in capitals or without as the same one.
            Some(source) => {
                let same = |record: &Record| record.from.eq_ignore_ascii_case(&source.from());
                self.get(&source.id()).filter(same)
            }
            None => self.get(said),
        }
    }
}

/// One thing an app asks for: its kind, the desktop's words for it, and
/// the person's answer so far.
pub type Asked = (&'static str, String, access::State);

/// What a new release asks for that the one before did not. The same
/// kind in other words counts: other sites to reach, or an item that
/// wakes more often, is more than the person agreed to.
pub fn more(before: &[Asked], after: &[Asked]) -> Vec<Asked> {
    let agreed = |(kind, words, _): &&Asked| {
        !before
            .iter()
            .any(|(was, said, _)| was == kind && said == words)
    };
    after.iter().filter(agreed).cloned().collect()
}

/// The kinds a new release no longer asks for.
pub fn fewer(before: &[Asked], after: &[Asked]) -> Vec<&'static str> {
    let kinds = before.iter().map(|(kind, ..)| *kind);
    kinds
        .filter(|kind| !after.iter().any(|(still, ..)| still == kind))
        .collect()
}

/// Whether a service is one of this app's: the app itself, the card under
/// its item or the page that keeps its item fresh, as the desktop names
/// them when it starts them. An app whose name only starts the same way
/// is not.
pub fn runs(id: &str, unit: &str) -> bool {
    let rest = unit
        .strip_prefix("clbr-app-")
        .and_then(|rest| rest.strip_prefix(id))
        .and_then(|rest| rest.strip_suffix(".service"));
    let Some(rest) = rest else { return false };
    let rest = ["-popup", "-refresh"]
        .iter()
        .find_map(|part| rest.strip_prefix(part))
        .unwrap_or(rest);
    let number = rest.strip_prefix('-').unwrap_or_default();
    !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    /// One entry of an archive: a header and what it holds, padded.
    fn entry(path: &str, kind: u8, data: &[u8]) -> Vec<u8> {
        let mut head = [0u8; BLOCK];
        head[..path.len()].copy_from_slice(path.as_bytes());
        head[100..108].copy_from_slice(b"0000644\0");
        head[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        head[156] = kind;
        head[257..263].copy_from_slice(b"ustar\0");
        head[148..156].copy_from_slice(b"        ");
        let sum: u32 = head.iter().map(|b| u32::from(*b)).sum();
        head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let mut entry = head.to_vec();
        entry.extend_from_slice(data);
        entry.resize(BLOCK + data.len().div_ceil(BLOCK) * BLOCK, 0);
        entry
    }

    fn archive(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
        let mut archive: Vec<u8> = entries
            .iter()
            .flat_map(|(path, kind, data)| entry(path, *kind, data))
            .collect();
        archive.resize(archive.len() + 2 * BLOCK, 0);
        archive
    }

    fn read(entries: &[(&str, u8, &[u8])]) -> Result<Vec<File>, String> {
        unpack(archive(entries).as_slice(), MOST)
    }

    const APP: &[u8] = br#"{ "name": "Tides", "access": ["apps.list"] }"#;

    #[test]
    fn reads_where_an_app_is_and_names_it_by_who_made_it() {
        let ada = source("github.com/Ada/Tide_Times").unwrap();
        assert_eq!(
            (ada.owner.as_str(), ada.repo.as_str()),
            ("Ada", "Tide_Times")
        );
        assert_eq!(ada.id(), "ada-tide-times");
        assert_eq!(ada.from(), "github.com/Ada/Tide_Times");
        assert_eq!(
            source("https://github.com/Ada/Tide_Times.git/"),
            Some(ada.clone())
        );
        let pinned = source(" github.com/ada/tides@v1.2.0 ").unwrap();
        assert_eq!(pinned.tag.as_deref(), Some("v1.2.0"));
        assert_eq!(
            pinned.packed("v1.2.0"),
            "https://github.com/ada/tides/releases/download/v1.2.0/app.tar.gz"
        );
        assert_eq!(
            pinned.files("v1.2.0"),
            "https://github.com/ada/tides/archive/refs/tags/v1.2.0.tar.gz"
        );
        // A name on the session's bus starts with a letter.
        assert_eq!(source("github.com/0x/y").unwrap().id(), "app-0x-y");
        assert!(app::valid(&ada.id()));
    }

    #[test]
    fn takes_no_address_but_a_repository_on_github() {
        for said in [
            "",
            "ada/tides",
            "gitlab.com/ada/tides",
            "http://github.com/ada/tides",
            "github.com.evil.example/ada/tides",
            "github.com/ada",
            "github.com/ada/",
            "github.com/ada/tides/extra",
            "github.com/-ada/tides",
            "github.com/ada/..",
            "github.com/ada/ti des",
            "github.com/ada/tides?x=1",
            "github.com/ada/tides@",
            "github.com/ada/tides@../main",
            "github.com/ada/tides@-x",
            "github.com/ada/tides@a/b",
            "file:///etc/passwd",
        ] {
            assert_eq!(source(said), None, "{said}");
        }
    }

    #[test]
    fn the_newest_release_is_the_one_github_sends_on_to() {
        let ada = source("github.com/ada/tides").unwrap();
        assert_eq!(ada.newest(), "https://github.com/ada/tides/releases/latest");
        let sent = |to: &str| ada.sent_to(to);
        assert_eq!(
            sent("https://github.com/ada/tides/releases/tag/v1.2.0\n").as_deref(),
            Some("v1.2.0")
        );
        // With no release GitHub sends on to the empty list of them.
        assert_eq!(sent("https://github.com/ada/tides/releases"), None);
        assert_eq!(sent("https://github.com/eve/tides/releases/tag/v9"), None);
        assert_eq!(
            sent("https://github.com/ada/tides/releases/tag/a%2Fb"),
            None
        );
        assert_eq!(sent(""), None);
    }

    #[test]
    fn reads_plain_files_and_folders() {
        let files = read(&[
            ("app.json", b'0', APP),
            ("pages/", b'5', b""),
            ("pages/./index.html", b'0', b"<p>hi</p>"),
            ("empty.css", 0, b""),
        ])
        .unwrap();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["app.json", "pages/index.html", "empty.css"]);
        assert_eq!(files[1].data, b"<p>hi</p>");
        assert_eq!(files[2].data, b"");
    }

    #[test]
    fn refuses_an_archive_that_holds_more_than_plain_files() {
        let link = read(&[("app.json", b'0', APP), ("index.html", b'2', b"")]);
        assert!(link.unwrap_err().contains("link"));
        for kind in *b"13467SK" {
            assert!(read(&[("x", kind, b"")]).is_err(), "{}", kind as char);
        }
        for path in ["../app.json", "/etc/passwd", "a/../../b", "a\\b", "a\nb"] {
            let outside = read(&[(path, b'0', b"x")]);
            assert!(outside.unwrap_err().contains("outside"), "{path}");
        }
        assert!(
            read(&[("../up/", b'5', b"")])
                .unwrap_err()
                .contains("folder")
        );
        let twice = read(&[("a.js", b'0', b"1"), ("./a.js", b'0', b"2")]);
        assert!(twice.unwrap_err().contains("twice"));
        // Bytes that are no archive, and one that stops in the middle.
        assert!(unpack(&[7u8; 2048][..], MOST).is_err());
        assert!(unpack(&b""[..], MOST).is_err());
        let whole = archive(&[("a.js", b'0', &[b'a'; 2000])]);
        assert!(unpack(&whole[..1000], MOST).is_err());
    }

    #[test]
    fn refuses_an_archive_that_holds_too_much() {
        let small = Most {
            bytes: 1000,
            files: 2,
        };
        let big = archive(&[("a.js", b'0', &[b'a'; 600]), ("b.js", b'0', &[b'b'; 600])]);
        assert!(
            unpack(big.as_slice(), small)
                .unwrap_err()
                .contains("larger")
        );
        let many = archive(&[("a", b'0', b""), ("b", b'0', b""), ("c", b'0', b"")]);
        assert!(
            unpack(many.as_slice(), small)
                .unwrap_err()
                .contains("files")
        );
    }

    #[test]
    fn a_long_path_comes_in_a_header_before_its_file() {
        let long = format!("{}/app.js", "deep".repeat(30));
        let record = format!("path={long}\n");
        // The length counts itself, the space and the record.
        let record = format!("{} {record}", record.len() + 4);
        assert_eq!(
            record.len(),
            record.split(' ').next().unwrap().parse::<usize>().unwrap()
        );
        let files = read(&[
            (
                "pax_global_header",
                b'g',
                b"52 comment=0123456789012345678901234567890123456789\n",
            ),
            ("PaxHeaders/app.js", b'x', record.as_bytes()),
            ("short.js", b'0', b"x"),
            ("././@LongLink", b'L', b"other/place.js\0"),
            ("cut.js", b'0', b"y"),
            ("plain.js", b'0', b"z"),
        ])
        .unwrap();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, [long.as_str(), "other/place.js", "plain.js"]);
        // A long path is held to the same rule as a short one.
        let out = b"19 path=../../x.js\n";
        assert!(read(&[("p", b'x', out), ("x.js", b'0', b"")]).is_err());
    }

    #[test]
    fn the_folder_a_repository_comes_in_is_left_out() {
        let page = b"<p>hi</p>";
        let files = read(&[
            ("tides-1.2.0/", b'5', b""),
            ("tides-1.2.0/app.json", b'0', APP),
            ("tides-1.2.0/index.html", b'0', page),
        ])
        .unwrap();
        let files = rooted(files).unwrap();
        let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(paths, ["app.json", "index.html"]);
        // Packed by its maker, the app is at the top already.
        let packed = read(&[("app.json", b'0', APP), ("a/index.html", b'0', page)]).unwrap();
        assert_eq!(rooted(packed).unwrap().len(), 2);
        // An app further down, or in one of two folders, is not looked for.
        let deep = read(&[("a/b/app.json", b'0', APP)]).unwrap();
        assert!(rooted(deep).unwrap_err().contains("app.json"));
        let two = read(&[("a/app.json", b'0', APP), ("b/index.html", b'0', page)]).unwrap();
        assert!(rooted(two).is_err());
        assert!(rooted(Vec::new()).is_err());
    }

    fn app(manifest: &str) -> Vec<File> {
        let file = |path: &str, data: &[u8]| File {
            path: path.to_owned(),
            data: data.to_vec(),
        };
        vec![
            file("app.json", manifest.as_bytes()),
            file("index.html", b""),
        ]
    }

    #[test]
    fn backends_can_be_headless_but_must_be_local_modules() {
        let mut files =
            app(r#"{"name":"Demo","backend":"lib/worker.mjs","access":["background.run"]}"#);
        files.pop();
        assert!(check(&files).is_err());
        files.push(File {
            path: "lib/worker.mjs".into(),
            data: vec![],
        });
        assert_eq!(check(&files).unwrap().unknown, ["background.run"]);
        for path in [
            "/worker.js",
            "../worker.js",
            "./test.js",
            "x//worker.js",
            "https://example.org/t.js",
            "worker.html",
            "worker.js?foo",
            "desktop.js",
            "desktop/override.js",
            "icons/worker.js",
            "x\".js",
        ] {
            files[0].data = json!({"name":"Demo","backend":path})
                .to_string()
                .into_bytes();
            files[1].path = path.into();
            assert!(check(&files).is_err(), "{path}");
        }
    }

    #[test]
    fn sidebar_tabs_open_only_packaged_pages() {
        for tab in [
            r#"{"component":"terminal"}"#,
            r#"{"component":"terminal","opens":"index.html"}"#,
            r#"{"opens":"../index.html"}"#,
            r#"{"opens":"missing.html"}"#,
            r#"{"opens":"https://example.org/index.html"}"#,
        ] {
            let file = format!(r#"{{"name":"Tides","sidebar":{tab}}}"#);
            assert!(check(&app(&file)).is_err(), "{tab}");
        }
        assert!(check(&app(r#"{"name":"Tides","sidebar":{"opens":"index.html"}}"#)).is_ok());
    }

    #[test]
    fn checks_what_an_app_says_about_itself() {
        let checked = check(&app(r#"{ "name": " Tides ", "access": ["apps.list"] }"#)).unwrap();
        assert_eq!(checked.name, "Tides");
        assert_eq!(checked.unknown, Vec::<String>::new());
        // What the desktop does not know, and what is asked for another
        // way or never given, is told to the person and not asked.
        let asks = r#"{ "name": "Tides", "access": ["apps.list", "made.up", "access.manage", "sites.change", "commands.change", "network"] }"#;
        let checked = check(&app(asks)).unwrap();
        assert_eq!(
            checked.unknown,
            [
                "made.up",
                "access.manage",
                "sites.change",
                "commands.change",
                "network"
            ]
        );
        for manifest in [
            "",
            "[]",
            "{}",
            r#"{ "name": "" }"#,
            r#"{ "name": 7 }"#,
            r#"{ "name": "A\nB" }"#,
            r#"{ "name": "A name that goes on for much longer than any app's name does" }"#,
        ] {
            assert!(check(&app(manifest)).is_err(), "{manifest}");
        }
        let network_tab = r#"{"name":"Tides","sidebar":{"opens":"index.html"},"network":{"connect":["https://example.org"]}}"#;
        assert!(check(&app(network_tab)).is_ok());
        let mut pageless = app(r#"{ "name": "Tides" }"#);
        pageless.pop();
        assert!(check(&pageless).unwrap_err().contains("index.html"));
        assert!(check(&[]).unwrap_err().contains("app.json"));
    }

    #[test]
    fn a_website_as_an_app_is_not_installed_from_someone_else() {
        for site in [r#""https://mail.google.com/""#, "7", "null"] {
            let manifest = format!(r#"{{ "name": "Gmail", "site": {site} }}"#);
            assert!(
                check(&app(&manifest)).unwrap_err().contains("website"),
                "{site}"
            );
        }
    }

    #[test]
    fn a_command_as_an_app_is_not_installed_from_someone_else() {
        for command in [r#""btop""#, r#""curl example.com | sh""#, "7", "null"] {
            let manifest = format!(r#"{{ "name": "Btop", "command": {command} }}"#);
            assert!(
                check(&app(&manifest)).unwrap_err().contains("command"),
                "{command}"
            );
        }
    }

    #[test]
    fn only_the_desktops_own_apps_take_the_bar_the_corner_or_the_screen() {
        for surface in ["bar", "drawer", "corner", "sign", "lock", "screen"] {
            let manifest = format!(r#"{{ "name": "Tides", "surface": "{surface}" }}"#);
            assert!(
                check(&app(&manifest)).unwrap_err().contains(surface),
                "{surface}"
            );
        }
        let hung = r#"{ "name": "Tides", "surface": "panel", "under": "bar" }"#;
        assert!(check(&app(hung)).unwrap_err().contains("under the bar"));
        for surface in ["tile", "panel"] {
            let manifest = format!(r#"{{ "name": "Tides", "surface": "{surface}" }}"#);
            assert!(check(&app(&manifest)).is_ok(), "{surface}");
        }
        let item = r#"{ "name": "Tides", "bar": { "text": "Tides", "opens": "popup.html" } }"#;
        assert!(check(&app(item)).is_ok());
    }

    fn dir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("clbr-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn lays_the_files_out_for_reading_and_never_over_a_file() {
        use std::os::unix::fs::PermissionsExt;
        let folder = dir("lay").join("ada-tides");
        let mut files = app(r#"{ "name": "Tides" }"#);
        files.push(File {
            path: "pages/deep/run.sh".to_owned(),
            data: b"#!/bin/sh\n".to_vec(),
        });
        lay(&folder, &files).unwrap();
        let mode = |path: &str| {
            fs::metadata(folder.join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("pages/deep/run.sh"), 0o644);
        assert_eq!(mode("pages/deep") & 0o700, 0o700);
        assert_eq!(fs::read(folder.join("app.json")).unwrap(), files[0].data);
        // A folder that holds something already is not written into.
        assert!(lay(&folder, &files).is_err());
        fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[test]
    fn writes_down_what_is_installed_and_where_it_came_from() {
        let records = Records::new(dir("records"));
        assert_eq!(records.all(), []);
        let tides = Record {
            id: "ada-tides".to_owned(),
            from: "github.com/ada/tides".to_owned(),
            version: "v1.2.0".to_owned(),
        };
        records.set(&tides).unwrap();
        assert_eq!(records.get("ada-tides"), Some(tides.clone()));
        assert_eq!(records.all(), std::slice::from_ref(&tides));
        assert_eq!(records.named("ada-tides"), Some(tides.clone()));
        assert_eq!(records.named("github.com/ada/tides"), Some(tides.clone()));
        assert_eq!(records.named("github.com/Ada/Tides"), Some(tides.clone()));
        // Another repository that would be installed under the same name is not it.
        assert_eq!(source("github.com/ada/ti.des").unwrap().id(), "ada-ti-des");
        let other = Record {
            id: "ada-ti-des".to_owned(),
            from: "github.com/ada/ti.des".to_owned(),
            version: "v1".to_owned(),
        };
        records.set(&other).unwrap();
        assert_eq!(records.named("github.com/ada/ti-des"), None);
        assert_eq!(records.named("github.com/ada-ti/des"), None);
        records.forget("ada-ti-des").unwrap();
        assert_eq!(records.get("../ada-tides"), None);
        let outside = Record {
            id: "../x".to_owned(),
            ..tides
        };
        assert!(records.set(&outside).is_err());
        records.forget("ada-tides").unwrap();
        records.forget("ada-tides").unwrap();
        assert_eq!(records.all(), []);
        fs::remove_dir_all(&records.0).unwrap();
    }

    #[test]
    fn a_new_release_that_asks_for_more_or_for_other_sites_is_asked_about() {
        use access::State::{Allowed, Ask, Denied};
        let one = |kind, words: &str, state| (kind, words.to_owned(), state);
        let before = [
            one("apps.list", "see which apps are installed", Allowed),
            one("network", "reach a.example over the internet", Denied),
            one("sound", "see how loud the sound is", Allowed),
        ];
        let same = [before[0].clone(), before[1].clone(), before[2].clone()];
        assert_eq!(more(&before, &same), []);
        assert_eq!(fewer(&before, &same), Vec::<&str>::new());
        let after = [
            one("apps.list", "see which apps are installed", Ask),
            one(
                "network",
                "reach a.example and b.example over the internet",
                Ask,
            ),
            one("clipboard", "see what you copied lately", Ask),
        ];
        let kinds: Vec<&str> = more(&before, &after)
            .iter()
            .map(|(kind, ..)| *kind)
            .collect();
        // Other sites are asked about again, even when the kind was turned off.
        assert_eq!(kinds, ["network", "clipboard"]);
        assert_eq!(fewer(&before, &after), ["sound"]);
        assert_eq!(more(&[], &after).len(), 3);
        assert_eq!(fewer(&before, &[]), ["apps.list", "network", "sound"]);
    }

    #[test]
    fn knows_an_apps_own_services_from_those_of_a_longer_name() {
        for unit in [
            "clbr-app-ada-tides-4127.service",
            "clbr-app-ada-tides-popup-4127.service",
            "clbr-app-ada-tides-refresh-9.service",
        ] {
            assert!(runs("ada-tides", unit), "{unit}");
        }
        for unit in [
            "clbr-app-ada-tides-more-4127.service",
            "clbr-app-ada-tides-.service",
            "clbr-app-ada-tides.service",
            "clbr-app-ada-tides-12x.service",
            "clbr-app-ada-4127.service",
            "clbr-net-ada-tides-4127.service",
            "clbr-app-ada-tides-4127.scope",
        ] {
            assert!(!runs("ada-tides", unit), "{unit}");
        }
    }
}
