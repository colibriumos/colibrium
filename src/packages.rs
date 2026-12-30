//! Knows the software this computer can install. Packages come from
//! pacman's lists. An app's name, maker and icon come from the catalog Arch
//! ships beside them. Nothing here changes the computer.
use quick_xml::{Reader, events::Event};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::SystemTime,
};

/// Where the catalog of apps is installed, by `archlinux-appstream-data`.
const CATALOG: &str = "/usr/share/swcatalog";

/// Where pacman keeps its lists and what is installed.
const PACMAN: &str = "/var/lib/pacman";

/// The width a picture needs to fill a row in a list.
const ROW: u32 = 64;

/// Parts of a catalog entry that are long and not shown.
const PASSED: [&str; 11] = [
    "releases",
    "screenshots",
    "provides",
    "languages",
    "content_rating",
    "requires",
    "recommends",
    "supports",
    "suggests",
    "bundle",
    "custom",
];

/// Marks inside a sentence, which do not end it.
const INLINE: [&str; 6] = ["em", "code", "b", "i", "strong", "a"];

/// One package from pacman's lists.
#[derive(Debug, PartialEq)]
pub struct Package {
    repo: String,
    name: String,
    version: String,
    about: String,
    /// The version on this computer, when it is installed.
    have: Option<String>,
    /// Whether the person asked for it, and it did not come with another.
    chosen: bool,
    /// The name and what it is about in small letters, to search in.
    low: String,
}

/// What the catalog says about an app inside a package.
#[derive(Debug, Default, PartialEq)]
pub struct App {
    package: String,
    name: String,
    summary: String,
    maker: Option<String>,
    /// The pictures the catalog has, each with its width, smallest first.
    icons: Vec<(u32, PathBuf)>,
    site: Option<String>,
    text: String,
    /// Keywords and categories in small letters.
    words: Vec<String>,
    kind: String,
}

/// App and package names are plain, so they are safe to hand to pacman and
/// to put in an address.
pub fn named(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"@._+-".contains(&b);
    name.len() <= 128
        && name.bytes().all(plain)
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
}

/// Where the Papirus icon set keeps its pictures of apps. Arch Linux's
/// catalog has a picture only for an app in its own lists, so this set
/// stands in for the rest: a community build, or a tool with no app page.
pub const SET: &str = "/usr/share/icons/Papirus/64x64/apps";

/// What a package's name may end with that its picture's name leaves out.
const ENDINGS: [&str; 6] = [
    "-bin",
    "-git",
    "-desktop",
    "-appimage",
    "-stable",
    "-electron",
];

/// The picture the icon set in `folder` has for a package, by its name or
/// by its name without such an ending. A picture that leads out of the set
/// is not used.
pub fn drawn_within(folder: &Path, package: &str) -> Option<PathBuf> {
    if !named(package) {
        return None;
    }
    let set = folder.ancestors().nth(2)?.canonicalize().ok()?;
    let mut names = vec![package];
    while let Some(shorter) = ENDINGS
        .iter()
        .find_map(|ending| names[names.len() - 1].strip_suffix(ending))
    {
        names.push(shorter);
    }
    names.iter().find_map(|name| {
        let file = folder.join(format!("{name}.svg")).canonicalize().ok()?;
        (file.starts_with(&set) && file.is_file()).then_some(file)
    })
}

/// The picture the icon set on this computer has for a package.
pub fn drawn(package: &str) -> Option<PathBuf> {
    drawn_within(Path::new(SET), package)
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reads one catalog file. The pictures it names are under `icons`.
fn catalog(input: impl BufRead, icons: &Path) -> Vec<App> {
    let mut reader = Reader::from_reader(input);
    let (mut buffer, mut text) = (Vec::new(), String::new());
    let mut path: Vec<String> = Vec::new();
    // How deep the part being passed over started.
    let mut passing: Option<usize> = None;
    let (mut origin, mut apps, mut app) = (String::new(), Vec::new(), None::<App>);
    // The width of the cached picture being read, and whether a link is the app's site.
    let (mut width, mut home) = (None::<u32>, false);
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(start)) => {
                let name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
                let attribute = |key: &str| {
                    let found = start.try_get_attribute(key).ok().flatten()?;
                    Some(found.unescape_value().ok()?.into_owned())
                };
                path.push(name.clone());
                // Only the entry in English is kept.
                let other = attribute("xml:lang").is_some() || PASSED.contains(&name.as_str());
                if passing.is_none() && other {
                    passing = Some(path.len());
                }
                if passing.is_none() {
                    match name.as_str() {
                        "components" => origin = attribute("origin").unwrap_or_default(),
                        "component" => {
                            let kind = attribute("type").unwrap_or_default();
                            app = Some(App {
                                kind,
                                ..App::default()
                            });
                        }
                        "icon" => {
                            let cached = attribute("type").as_deref() == Some("cached");
                            width = attribute("width")
                                .filter(|_| cached)
                                .and_then(|width| width.parse().ok());
                        }
                        "url" => home = attribute("type").as_deref() == Some("homepage"),
                        _ => {}
                    }
                    if !INLINE.contains(&name.as_str()) {
                        text.clear();
                    }
                }
            }
            Ok(Event::Text(said)) if passing.is_none() => {
                if let Ok(said) = said.unescape() {
                    text.push_str(&said);
                }
            }
            Ok(Event::End(_)) => {
                let Some(name) = path.pop() else { continue };
                if let Some(depth) = passing {
                    if depth == path.len() + 1 {
                        passing = None;
                    }
                    continue;
                }
                if INLINE.contains(&name.as_str()) {
                    continue;
                }
                let said = squeeze(&text);
                text.clear();
                if name == "component" {
                    let whole = |app: &App| !app.package.is_empty() && !app.name.is_empty();
                    apps.extend(app.take().filter(whole));
                    continue;
                }
                let Some(app) = app.as_mut() else { continue };
                let described = path.iter().any(|part| part == "description");
                match (path.last().map_or("", String::as_str), name.as_str()) {
                    ("component", "name") => app.name = said,
                    ("component", "summary") => app.summary = said,
                    ("component", "pkgname") if named(&said) => app.package = said,
                    ("component", "developer_name") => drop(app.maker.get_or_insert(said)),
                    ("developer", "name") => app.maker = Some(said),
                    ("component", "url") if home => app.site = Some(said),
                    ("component", "icon") => {
                        let plain = !said.contains('/') && !said.starts_with('.');
                        if let Some(width) = width.take().filter(|_| plain) {
                            let folder = icons.join(&origin).join(format!("{width}x{width}"));
                            app.icons.push((width, folder.join(said)));
                            app.icons.sort();
                        }
                    }
                    ("keywords", "keyword") | ("categories", "category") => {
                        app.words.push(said.to_lowercase());
                    }
                    (_, "p") if described && !said.is_empty() => {
                        app.text.push_str(&said);
                        app.text.push('\n');
                    }
                    (_, "li") if described && !said.is_empty() => {
                        app.text.push_str("• ");
                        app.text.push_str(&said);
                        app.text.push('\n');
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buffer.clear();
    }
    apps
}

/// Reads what `pacman -Ss` prints with no words to look for: every package,
/// with a mark on those installed. `chosen` names the ones the person asked for.
fn listed(output: &str, chosen: &HashSet<&str>) -> Vec<Package> {
    let mut packages: Vec<Package> = Vec::new();
    for line in output.lines() {
        if line.starts_with(' ') {
            if let Some(last) = packages.last_mut().filter(|last| last.about.is_empty()) {
                last.about = line.trim().to_owned();
                last.low = format!("{}\n{}", last.name, last.about.to_lowercase());
            }
            continue;
        }
        let mut parts = line.split(' ');
        let full = parts.next().and_then(|full| full.split_once('/'));
        let (Some((repo, name)), Some(version)) = (full, parts.next()) else {
            continue;
        };
        // An installed package of another version says which.
        let have = line.rfind("[installed").map(|at| {
            let other = line[at..].strip_prefix("[installed: ");
            let other = other.and_then(|other| other.strip_suffix(']'));
            other.unwrap_or(version).to_owned()
        });
        packages.push(Package {
            repo: repo.to_owned(),
            name: name.to_owned(),
            version: version.to_owned(),
            about: String::new(),
            have,
            chosen: chosen.contains(name),
            low: name.to_owned(),
        });
    }
    packages
}

/// Reads what `pacman -Si` prints for one package: each name with its value.
fn fields(output: &str) -> HashMap<String, String> {
    let mut fields: HashMap<String, String> = HashMap::new();
    let mut last = String::new();
    for line in output.lines() {
        match line.split_once(" : ").filter(|_| !line.starts_with(' ')) {
            Some((name, value)) => {
                last = name.trim().to_owned();
                fields.insert(last.clone(), value.trim().to_owned());
            }
            // A long value carries on in the lines below it.
            None => {
                if let Some(value) = fields.get_mut(&last).filter(|_| line.starts_with(' ')) {
                    value.push('\n');
                    value.push_str(line.trim());
                }
            }
        }
    }
    fields
}

fn pacman(arguments: &[&str]) -> Option<String> {
    let output = Command::new("pacman")
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8(output.stdout).ok()
}

/// The package each file came with, from what `pacman -Qo` says. A file no
/// package owns has no line here.
fn owners(said: &str) -> HashMap<PathBuf, String> {
    let line = |line: &str| {
        let (file, package) = line.rsplit_once(" is owned by ")?;
        let name = package.split(' ').next()?;
        Some((PathBuf::from(file), name.to_owned()))
    };
    said.lines().filter_map(line).collect()
}

/// Which of these files the person put on the computer on purpose: one
/// from a package they asked for by name, or one no package owns. What
/// only came along with another package is left out.
fn asked_for(
    files: &[PathBuf],
    owners: &HashMap<PathBuf, String>,
    chosen: &str,
) -> HashSet<PathBuf> {
    let chosen: HashSet<&str> = chosen.lines().collect();
    let asked = |file: &&PathBuf| {
        owners
            .get(*file)
            .is_none_or(|package| chosen.contains(package.as_str()))
    };
    files.iter().filter(asked).cloned().collect()
}

/// What `chosen` found last, and what it was asked about and when.
type Asked = (Option<SystemTime>, Vec<PathBuf>, HashSet<PathBuf>);
static ASKED: Mutex<Option<Asked>> = Mutex::new(None);

/// Which of these files the person put on the computer on purpose. Pacman
/// is asked once and again only after something was installed or removed,
/// since asking takes longer than a page should wait to draw.
pub fn chosen(files: &[PathBuf]) -> HashSet<PathBuf> {
    let installed = fs::metadata(format!("{PACMAN}/local")).and_then(|folder| folder.modified());
    let installed = installed.ok();
    let mut kept = ASKED.lock().unwrap_or_else(|held| held.into_inner());
    if let Some((when, about, found)) = kept.as_ref()
        && *when == installed
        && about == files
    {
        return found.clone();
    }
    let mut ask = vec!["-Qo"];
    ask.extend(files.iter().filter_map(|file| file.to_str()));
    let owners = owners(&pacman(&ask).unwrap_or_default());
    let found = asked_for(files, &owners, &pacman(&["-Qqe"]).unwrap_or_default());
    *kept = Some((installed, files.to_vec(), found.clone()));
    found
}

/// A change to what is installed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Work {
    Install,
    Remove,
}

impl Work {
    /// What pacman is told, as the administrator. `--needed` installs
    /// nothing that is already there, and `-s` also removes what came with
    /// the package and nothing else needs.
    pub fn arguments(self, package: &str) -> Vec<String> {
        let told: &[&str] = match self {
            Work::Install => &["-S", "--needed", "--noconfirm", "--"],
            Work::Remove => &["-Rs", "--noconfirm", "--"],
        };
        let told = told.iter().map(|part| (*part).to_owned());
        told.chain([package.to_owned()]).collect()
    }
}

/// What a change would do, worked out by pacman without doing it.
#[derive(Debug, PartialEq)]
pub struct Plan {
    pub package: String,
    pub about: String,
    /// Where an install comes from.
    pub repo: Option<String>,
    /// Every package that would be installed or removed, the one asked for included.
    pub all: Vec<String>,
    /// How much an install would download, in bytes.
    pub download: u64,
}

/// Reads what pacman prints for `--print-format "%n %s"`: a name and a size to a line.
pub(crate) fn sized(output: &str) -> Vec<(String, u64)> {
    let rows = output.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let name = parts.next().filter(|name| named(name))?;
        Some((
            name.to_owned(),
            parts.next().and_then(|size| size.parse().ok()).unwrap_or(0),
        ))
    });
    rows.collect()
}

/// The names in what pacman printed, and the sum of their sizes.
pub(crate) fn targets(output: &str) -> (Vec<String>, u64) {
    let rows = sized(output);
    let download = rows.iter().map(|(_, size)| size).sum();
    (rows.into_iter().map(|(name, _)| name).collect(), download)
}

/// Why pacman would not do it, in words for the person.
pub(crate) fn trouble(package: &str, said: &str) -> String {
    let mut needing: Vec<&str> = said
        .lines()
        .filter_map(|line| line.split_once(" required by "))
        .map(|(_, needing)| needing.trim())
        .collect();
    needing.sort();
    needing.dedup();
    if !needing.is_empty() {
        let shown = needing
            .iter()
            .take(6)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        let rest = match needing.len().saturating_sub(6) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        return format!("{package} cannot be removed. Other software needs it: {shown}{rest}.");
    }
    if said.contains("target not found") {
        return format!("{package} is not something this computer knows of.");
    }
    let errors = said.lines().filter_map(|line| line.strip_prefix("error: "));
    let errors: Vec<&str> = errors.collect();
    match errors.is_empty() {
        true => said
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("pacman gave no reason.")
            .trim()
            .to_owned(),
        false => errors.join(". "),
    }
}

/// What pacman said went wrong after it was let run, for the person.
pub fn failure(work: Work, package: &str, said: &str) -> String {
    let doing = match work {
        Work::Install => "installed",
        Work::Remove => "removed",
    };
    format!("{package} was not {doing}. {}", trouble(package, said))
}

/// Runs pacman and gives whether it succeeded, what it printed and what it complained of.
pub(crate) fn run(arguments: &[&str]) -> Option<(bool, String, String)> {
    let output = Command::new("pacman")
        .args(arguments)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    Some((
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    ))
}

/// Works out what a change would do. Nothing is changed and no password is
/// needed. This takes a moment, so it runs away from the thread that draws.
pub fn plan(work: Work, package: &str) -> Result<Plan, String> {
    if !named(package) {
        return Err("That is not the name of a package.".to_owned());
    }
    let unread = || "The desktop could not run pacman.".to_owned();
    let (about, format) = match work {
        Work::Install => ("-Si", "%n %s"),
        Work::Remove => ("-Qi", "%n"),
    };
    let told = work.arguments(package);
    let mut arguments: Vec<&str> = vec![&told[0], "--print", "--print-format", format];
    arguments.extend(told[1..].iter().map(String::as_str));
    // Both questions are asked at once, since each takes pacman a moment.
    let (facts, change) = std::thread::scope(|scope| {
        let facts = scope.spawn(|| run(&[about, "--", package]));
        let change = run(&arguments);
        (facts.join().ok().flatten(), change)
    });
    let (known, facts, _) = facts.ok_or_else(unread)?;
    if !known {
        return Err(match work {
            Work::Install => format!("{package} is not something this computer knows of."),
            Work::Remove => format!("{package} is not installed."),
        });
    }
    let facts = fields(&facts);
    let (fine, printed, said) = change.ok_or_else(unread)?;
    if !fine {
        // pacman complains on one stream and names what stands in the way on the other.
        return Err(trouble(package, &format!("{said}{printed}")));
    }
    let (all, download) = targets(&printed);
    if all.is_empty() {
        return Err(format!("{package} is already installed."));
    }
    Ok(Plan {
        package: package.to_owned(),
        about: facts.get("Description").cloned().unwrap_or_default(),
        repo: facts.get("Repository").cloned(),
        all,
        download,
    })
}

/// A number of bytes in the unit a person would use.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.0),
    }
}

/// What pacman's lists say about one package. This takes a moment, so it
/// is asked for away from the thread that draws.
pub fn details(package: &str) -> Option<HashMap<String, String>> {
    if !named(package) {
        return None;
    }
    let listed = fields(&pacman(&["-Si", "--", package])?);
    if !listed.is_empty() {
        return Some(listed);
    }
    // A community build is in no list, so what was installed says what it is.
    let installed = fields(&pacman(&["-Qi", "--", package])?);
    (!installed.is_empty()).then_some(installed)
}

/// Whether a package is in Arch Linux's own lists.
pub fn details_listed(package: &str) -> bool {
    named(package) && run(&["-Si", "--", package]).is_some_and(|(known, ..)| known)
}

/// The name of the place a community build is said to come from, where a
/// package from Arch Linux names its list.
pub const COMMUNITY: &str = "community";

/// Reads what `pacman -Qmi` prints: the installed packages that are in none
/// of Arch Linux's lists, which on this desktop are community builds.
fn foreign(output: &str, chosen: &HashSet<&str>) -> Vec<Package> {
    let blocks = output.split("\n\n").map(fields);
    let packages = blocks.filter_map(|block| {
        let name = block.get("Name").filter(|name| named(name))?;
        let version = block.get("Version")?;
        let about = block.get("Description").cloned().unwrap_or_default();
        Some(Package {
            repo: COMMUNITY.to_owned(),
            name: name.clone(),
            version: version.clone(),
            low: format!("{name}\n{}", about.to_lowercase()),
            about,
            have: Some(version.clone()),
            chosen: chosen.contains(name.as_str()),
        })
    });
    packages.collect()
}

/// The names of the community builds installed on this computer.
pub fn foreign_names() -> HashSet<String> {
    let printed = pacman(&["-Qqm"]).unwrap_or_default();
    printed.lines().map(str::to_owned).collect()
}

/// When a folder and the files in it last changed.
fn changed(folder: &str) -> Option<SystemTime> {
    let time = |path: &Path| fs::metadata(path).and_then(|file| file.modified()).ok();
    let inside = fs::read_dir(folder).ok()?.flatten();
    inside
        .filter_map(|entry| time(&entry.path()))
        .chain(time(Path::new(folder)))
        .max()
}

/// When the lists, the installed packages and the catalog last changed.
type Stamp = [Option<SystemTime>; 3];

fn stamp() -> Stamp {
    let local = fs::metadata(format!("{PACMAN}/local")).and_then(|folder| folder.modified());
    [
        changed(&format!("{PACMAN}/sync")),
        local.ok(),
        changed(&format!("{CATALOG}/xml")),
    ]
}

/// Every package and app, read once and searched in memory.
pub struct Catalog {
    packages: Vec<Package>,
    apps: Arc<Vec<App>>,
    /// The apps inside each package, by where they are in `apps`.
    inside: HashMap<String, Vec<usize>>,
    stamp: Stamp,
    /// The icon set's folder, for what the catalog has no picture of.
    set: PathBuf,
}

/// How well something matches what was typed. Higher comes first.
type Score = u32;

impl Catalog {
    fn new(packages: Vec<Package>, apps: Arc<Vec<App>>, stamp: Stamp, set: &Path) -> Catalog {
        let mut inside: HashMap<String, Vec<usize>> = HashMap::new();
        let shown = [
            "desktop-application",
            "console-application",
            "web-application",
        ];
        for (at, app) in apps.iter().enumerate() {
            if shown.contains(&app.kind.as_str()) {
                inside.entry(app.package.clone()).or_default().push(at);
            }
        }
        Catalog {
            packages,
            apps,
            inside,
            stamp,
            set: set.to_owned(),
        }
    }

    /// Reads pacman's lists and the catalog. With the catalog read `before`
    /// and unchanged since, only the lists are read again. This takes most
    /// of a second, so it runs away from the thread that draws.
    pub fn load(before: Option<(Arc<Vec<App>>, Option<SystemTime>)>) -> Catalog {
        let stamp = stamp();
        let apps = match before {
            Some((apps, read)) if read == stamp[2] => apps,
            _ => Arc::new(apps()),
        };
        let chosen = pacman(&["-Qqe"]).unwrap_or_default();
        let chosen: HashSet<&str> = chosen.lines().collect();
        let mut packages = listed(&pacman(&["-Ss"]).unwrap_or_default(), &chosen);
        packages.extend(foreign(&pacman(&["-Qmi"]).unwrap_or_default(), &chosen));
        Catalog::new(packages, apps, stamp, Path::new(SET))
    }

    /// What to hand `load` so it reads only what changed.
    pub fn kept(&self) -> (Arc<Vec<App>>, Option<SystemTime>) {
        (self.apps.clone(), self.stamp[2])
    }

    /// Whether nothing was installed, removed or listed since this was read.
    pub fn fresh(&self) -> bool {
        self.stamp == stamp()
    }

    fn apps_in(&self, package: &str) -> impl Iterator<Item = &App> {
        let inside = self.inside.get(package).map_or(&[][..], Vec::as_slice);
        inside.iter().map(|at| &self.apps[*at])
    }

    /// The app that stands for a package: the first with a picture.
    fn face(&self, package: &str) -> Option<&App> {
        let with = self.apps_in(package).find(|app| !app.icons.is_empty());
        with.or_else(|| self.apps_in(package).next())
    }

    fn row(&self, package: &Package, app: Option<&App>) -> Value {
        let about = app
            .map(|app| &app.summary)
            .filter(|about| !about.is_empty());
        json!({
            "package": package.name,
            "name": app.map_or(&package.name, |app| &app.name),
            "about": about.unwrap_or(&package.about),
            "maker": app.and_then(|app| app.maker.as_ref()),
            "version": package.version,
            "repo": package.repo,
            "installed": package.have.is_some(),
            "newer": package.have.as_ref().is_some_and(|have| *have != package.version),
            "app": app.is_some(),
            "icon": app.is_some_and(|app| !app.icons.is_empty())
                || drawn_within(&self.set, &package.name).is_some(),
        })
    }

    /// A short collection in the order requested, omitting missing packages.
    pub fn lookup(&self, names: &[String]) -> Value {
        names
            .iter()
            .filter_map(|name| {
                let package = self.packages.iter().find(|p| p.name == *name)?;
                Some(self.row(package, self.face(name)))
            })
            .collect()
    }

    /// The packages that match every word typed, best first: up to `limit`
    /// apps and up to `limit` packages that are not apps.
    pub fn search(&self, query: &str, limit: usize) -> Value {
        let query = query.to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return json!([]);
        }
        let whole = words.join(" ");
        let mut found: Vec<(Score, &Package, Option<&App>)> = Vec::new();
        for package in &self.packages {
            let apps = self.apps_in(&package.name);
            let app = apps
                .filter_map(|app| Some((matches(app, &whole, &words)?, app)))
                .max_by_key(|(score, _)| *score);
            let plain = fits(package, &whole, &words);
            let score = app.map(|(score, _)| score).max(plain);
            if let Some(score) = score {
                let app = app.map(|(_, app)| app);
                found.push((score, package, app.or_else(|| self.face(&package.name))));
            }
        }
        found.sort_by(|(a, one, _), (b, other, _)| {
            let short = one.name.len().cmp(&other.name.len());
            b.cmp(a).then(short).then_with(|| one.name.cmp(&other.name))
        });
        // Apps and other packages each get up to `limit`, so a crowd of one
        // kind does not push out the other.
        let (mut apps, mut rest) = (0, 0);
        let mut room = |app: &Option<&App>| {
            let count = if app.is_some() { &mut apps } else { &mut rest };
            *count += 1;
            *count <= limit
        };
        let rows = found.iter().filter(|(_, _, app)| room(app));
        rows.map(|(_, package, app)| self.row(package, *app))
            .collect()
    }

    /// What is on this computer that the person would know: apps first,
    /// then the packages they asked for by name.
    pub fn installed(&self) -> Value {
        let mut rows: Vec<(&Package, Option<&App>)> = Vec::new();
        for package in self
            .packages
            .iter()
            .filter(|package| package.have.is_some())
        {
            let app = self.face(&package.name);
            if app.is_some() || package.chosen {
                rows.push((package, app));
            }
        }
        rows.sort_by_cached_key(|(package, app)| {
            let name = app.map(|app| app.name.to_lowercase());
            (app.is_none(), name, package.name.clone())
        });
        rows.iter()
            .map(|(package, app)| self.row(package, *app))
            .collect()
    }

    /// One package in full. `details` is what pacman's lists say about it.
    pub fn info(&self, name: &str, details: &HashMap<String, String>) -> Option<Value> {
        let package = self.packages.iter().find(|package| package.name == name)?;
        let app = self.face(name);
        let field = |name: &str| details.get(name).filter(|value| *value != "None");
        // The packager's address is left out.
        let packager = field("Packager").map(|who| who.split(" <").next().unwrap_or(who));
        // What was built on this computer names nobody.
        let packager = packager.filter(|who| *who != "Unknown Packager");
        let needs = field("Depends On").map_or(0, |needs| needs.split_whitespace().count());
        let mut row = self.row(package, app);
        let more = json!({
            "text": app.map_or("", |app| app.text.trim_end()),
            "site": app.and_then(|app| app.site.as_ref()).or(field("URL")),
            "license": field("Licenses"),
            "download": field("Download Size"),
            "size": field("Installed Size"),
            "packager": packager,
            "built": field("Build Date"),
            "needs": needs,
            "have": package.have,
            "signed": field("Validated By").is_some_and(|by| by.contains("Signature")),
        });
        row.as_object_mut()?.extend(more.as_object()?.clone());
        Some(row)
    }

    /// The picture of the app inside a package: the largest there is, or
    /// with `small` the smallest that still fills a row. A package the
    /// catalog has no picture for, or does not know, gets the icon set's.
    pub fn icon(&self, package: &str, small: bool) -> Option<PathBuf> {
        let icons = self.face(package).map_or(&[][..], |app| &app.icons);
        let fills = icons.iter().find(|(width, _)| *width >= ROW);
        let own = fills.filter(|_| small).or(icons.last());
        let own = own.map(|(_, file)| file.clone());
        own.or_else(|| drawn_within(&self.set, package))
    }
}

/// How well an app matches: every word typed must be somewhere in it.
fn matches(app: &App, whole: &str, words: &[&str]) -> Option<Score> {
    let name = app.name.to_lowercase();
    if name == whole {
        return Some(100);
    }
    if app.package == whole {
        return Some(95);
    }
    // A generic browser search should prefer web browsers to, for
    // example, an icon browser. Exact names above still win.
    if whole == "browser" && app.words.iter().any(|word| word == "webbrowser") {
        return Some(90);
    }
    let summary = app.summary.to_lowercase();
    let each = |word: &&str| -> Option<Score> {
        if name.split_whitespace().any(|part| part.starts_with(word)) {
            Some(75)
        } else if name.contains(word) {
            Some(65)
        } else if app.words.iter().any(|known| known == word) {
            Some(55)
        } else if app.package.contains(word) {
            Some(45)
        } else if summary.contains(word) {
            Some(35)
        } else if app.words.iter().any(|known| known.contains(word)) {
            Some(20)
        } else {
            None
        }
    };
    let weakest = words.iter().map(each).min()??;
    // The words as typed, together, say more than the same words apart.
    let together = name.starts_with(whole) || (words.len() > 1 && summary.contains(whole));
    Some(weakest + u32::from(together) * 25)
}

/// How well a package matches by its own name and what it is about.
fn fits(package: &Package, whole: &str, words: &[&str]) -> Option<Score> {
    if package.name == whole {
        return Some(70);
    }
    let each = |word: &&str| -> Option<Score> {
        if package.name.starts_with(word) {
            Some(45)
        } else if package.name.contains(word) {
            Some(25)
        } else if package.low.contains(word) {
            Some(10)
        } else {
            None
        }
    };
    words.iter().map(each).min()?
}

/// Reads every catalog file on this computer.
fn apps() -> Vec<App> {
    let icons = Path::new(CATALOG).join("icons");
    let files = fs::read_dir(format!("{CATALOG}/xml")).into_iter().flatten();
    let mut apps = Vec::new();
    for file in files.flatten().map(|file| file.path()) {
        if !file.to_string_lossy().ends_with(".xml.gz") {
            continue;
        }
        let unpacked = Command::new("gzip")
            .arg("-dc")
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut unpacked) = unpacked else { continue };
        if let Some(text) = unpacked.stdout.take() {
            apps.extend(catalog(BufReader::new(text), &icons));
        }
        let _ = unpacked.wait();
    }
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRIES: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<components version="1.0" origin="archlinux-arch-extra">
<component type="desktop-application">
  <id>org.mozilla.firefox</id>
  <name>Firefox</name>
  <name xml:lang="de">Feuerfuchs</name>
  <summary>Fast, Private &amp; Safe Web Browser</summary>
  <summary xml:lang="de">Schnell</summary>
  <description>
    <p>When it comes to your life online,
      you have a <em>choice</em>.</p>
    <ul><li>Private</li></ul>
  </description>
  <description xml:lang="de"><p>Nein</p></description>
  <developer id="org.mozilla"><name>Mozilla</name><name xml:lang="de">Mozilla DE</name></developer>
  <pkgname>firefox</pkgname>
  <icon type="cached" width="64" height="64">firefox_firefox.jxl</icon>
  <icon type="cached" width="128" height="128">firefox_firefox.jxl</icon>
  <icon type="cached" width="48" height="48">firefox_firefox.jxl</icon>
  <icon type="stock">firefox</icon>
  <url type="bugtracker">https://bugzilla.mozilla.org/</url>
  <url type="homepage">https://www.firefox.com/</url>
  <categories><category>Network</category><category>WebBrowser</category></categories>
  <keywords><keyword>Internet</keyword></keywords>
  <keywords xml:lang="de"><keyword>Netz</keyword></keywords>
  <releases><release version="1"><description><p>Fixed things</p></description></release></releases>
</component>
<component type="desktop-application">
  <id>calc.desktop</id>
  <name>LibreOffice Calc</name>
  <summary>Spreadsheet</summary>
  <pkgname>libreoffice-fresh</pkgname>
  <icon type="cached" width="64" height="64">../../etc/passwd</icon>
</component>
<component type="addon">
  <id>an.addon</id>
  <name>Addon</name>
  <pkgname>firefox-addon</pkgname>
</component>
<component type="desktop-application">
  <id>no.package</id>
  <name>Nowhere</name>
</component>
</components>"#;

    const LIST: &str = "core/acl 2.4.0-1 [installed]
    Access control list utilities, libraries and headers
extra/firefox 162.0.2-1 [installed: 161.0-1]
    Fast, Private & Safe Web Browser
extra/firefox-addon 1-1
    An addon
extra/libreoffice-fresh 26.8-1 (libreoffice) [installed]
    LibreOffice branch which contains new features
extra/ripgrep 15.1-1
    A search tool that combines the usability of ag with the raw speed of grep
extra/webbrowser-thing 1-1
    Not an app";

    fn sample() -> Catalog {
        let apps = catalog(ENTRIES.as_bytes(), Path::new("/icons"));
        let chosen = HashSet::from(["firefox", "ripgrep"]);
        Catalog::new(
            listed(LIST, &chosen),
            Arc::new(apps),
            Stamp::default(),
            Path::new("/no/icon/set/here"),
        )
    }

    #[test]
    fn finds_a_picture_in_the_icon_set_by_name_or_without_an_ending() {
        let root = std::env::temp_dir().join(format!("clbr-set-{}", std::process::id()));
        let folder = root.join("Set/64x64/apps");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("slack.svg"), "<svg/>").unwrap();
        std::fs::write(root.join("outside.svg"), "<svg/>").unwrap();
        std::os::unix::fs::symlink("slack.svg", folder.join("slack-client.svg")).unwrap();
        std::os::unix::fs::symlink("../../../outside.svg", folder.join("leaves.svg")).unwrap();
        let real = folder.canonicalize().unwrap().join("slack.svg");
        assert_eq!(drawn_within(&folder, "slack"), Some(real.clone()));
        assert_eq!(drawn_within(&folder, "slack-desktop"), Some(real.clone()));
        assert_eq!(
            drawn_within(&folder, "slack-desktop-bin"),
            Some(real.clone())
        );
        assert_eq!(drawn_within(&folder, "slack-client"), Some(real));
        assert_eq!(drawn_within(&folder, "leaves"), None);
        assert_eq!(drawn_within(&folder, "../outside"), None);
        assert_eq!(drawn_within(&folder, "nothing"), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn reads_an_app_in_english_with_its_largest_picture() {
        let apps = catalog(ENTRIES.as_bytes(), Path::new("/icons"));
        assert_eq!(apps.len(), 3);
        let firefox = &apps[0];
        assert_eq!(firefox.name, "Firefox");
        assert_eq!(firefox.summary, "Fast, Private & Safe Web Browser");
        assert_eq!(firefox.maker.as_deref(), Some("Mozilla"));
        assert_eq!(firefox.site.as_deref(), Some("https://www.firefox.com/"));
        let picture = "/icons/archlinux-arch-extra/128x128/firefox_firefox.jxl";
        assert_eq!(firefox.icons.len(), 3);
        assert_eq!(firefox.icons[2], (128, PathBuf::from(picture)));
        let text = "When it comes to your life online, you have a choice.\n• Private\n";
        assert_eq!(firefox.text, text);
        assert_eq!(firefox.words, ["network", "webbrowser", "internet"]);
    }

    #[test]
    fn a_picture_named_outside_its_folder_is_left_out() {
        let apps = catalog(ENTRIES.as_bytes(), Path::new("/icons"));
        assert!(apps[1].icons.is_empty());
    }

    #[test]
    fn reads_the_list_with_what_is_installed() {
        let packages = listed(LIST, &HashSet::from(["ripgrep"]));
        assert_eq!(packages.len(), 6);
        assert_eq!(packages[0].have.as_deref(), Some("2.4.0-1"));
        assert_eq!(packages[1].have.as_deref(), Some("161.0-1"));
        assert_eq!(packages[2].have, None);
        assert_eq!(packages[3].have.as_deref(), Some("26.8-1"));
        assert_eq!(
            packages[3].about,
            "LibreOffice branch which contains new features"
        );
        assert!(packages[4].chosen && !packages[1].chosen);
    }

    #[test]
    fn collections_keep_order_and_skip_missing_packages() {
        let catalog = sample();
        let rows = catalog.lookup(&["ripgrep".into(), "missing".into(), "firefox".into()]);
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!(rows[0]["package"], "ripgrep");
        assert_eq!(rows[1]["installed"], true);
        assert_eq!(matches(&catalog.apps[0], "browser", &["browser"]), Some(90));
    }

    #[test]
    fn an_app_comes_before_a_package_of_a_similar_name() {
        let found = sample().search("Firefox", 10);
        let names: Vec<&str> = found
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["package"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["firefox", "firefox-addon"]);
        assert_eq!(found[0]["name"], "Firefox");
        assert_eq!(found[0]["maker"], "Mozilla");
        assert_eq!(found[0]["installed"], true);
        assert_eq!(found[0]["newer"], true);
        assert_eq!(found[1]["app"], false);
    }

    #[test]
    fn finds_an_app_by_what_it_is_and_a_package_by_what_it_does() {
        let catalog = sample();
        let browser = catalog.search("web browser", 10);
        assert_eq!(browser[0]["package"], "firefox");
        assert_eq!(
            catalog.search("calc", 10)[0]["package"],
            "libreoffice-fresh"
        );
        assert_eq!(catalog.search("grep speed", 10)[0]["package"], "ripgrep");
        // "Safe Web Browser" holds the words together. A category that only
        // contains a word says less.
        let firefox = &catalog.apps[0];
        assert_eq!(
            matches(firefox, "web browser", &["web", "browser"]),
            Some(60)
        );
        assert_eq!(
            matches(firefox, "browser fast", &["browser", "fast"]),
            Some(35)
        );
        assert_eq!(matches(firefox, "netw", &["netw"]), Some(20));
        assert_eq!(catalog.search("nothing-like-this", 10), json!([]));
        assert_eq!(catalog.search("  ", 10), json!([]));
        // Up to one app and one other package.
        let few = catalog.search("e", 1);
        let few: Vec<_> = few
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["app"].as_bool().unwrap())
            .collect();
        assert_eq!(few.len(), 2);
        assert!(few.contains(&true) && few.contains(&false));
    }

    #[test]
    fn installed_lists_apps_and_what_the_person_asked_for() {
        let installed = sample().installed();
        let names: Vec<&str> = installed
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["package"].as_str().unwrap())
            .collect();
        // acl came with something else and is not an app.
        assert_eq!(names, ["firefox", "libreoffice-fresh"]);
    }

    #[test]
    fn info_joins_the_catalog_and_the_list() {
        let details = fields(
            "Repository      : extra\nName            : firefox\nURL             : https://example.org/\n\
            Licenses        : MPL-2.0\nGroups          : None\nDepends On      : alsa-lib  bash  cairo\n\
            Optional Deps   : one: First\n                  two: Second\nInstalled Size  : 308.14 MiB\n\
            Packager        : Christian Hesse <someone@example.org>\nValidated By    : SHA-256 Sum  Signature\n",
        );
        assert_eq!(details["Optional Deps"], "one: First\ntwo: Second");
        let catalog = sample();
        let info = catalog.info("firefox", &details).unwrap();
        assert_eq!(info["site"], "https://www.firefox.com/");
        assert_eq!(info["license"], "MPL-2.0");
        assert_eq!(info["packager"], "Christian Hesse");
        assert_eq!(info["needs"], 3);
        assert_eq!(info["have"], "161.0-1");
        assert_eq!(info["signed"], true);
        assert_eq!(info["size"], "308.14 MiB");
        assert!(catalog.info("missing", &details).is_none());
        let picture = "/icons/archlinux-arch-extra/128x128/firefox_firefox.jxl";
        assert_eq!(
            catalog.icon("firefox", false).as_deref(),
            Some(Path::new(picture))
        );
        let small = "/icons/archlinux-arch-extra/64x64/firefox_firefox.jxl";
        assert_eq!(
            catalog.icon("firefox", true).as_deref(),
            Some(Path::new(small))
        );
        assert_eq!(catalog.icon("libreoffice-fresh", false), None);
    }

    #[test]
    fn tells_pacman_one_package_and_never_an_option() {
        let install = Work::Install.arguments("galculator");
        assert_eq!(
            install,
            ["-S", "--needed", "--noconfirm", "--", "galculator"]
        );
        assert_eq!(
            Work::Remove.arguments("jq"),
            ["-Rs", "--noconfirm", "--", "jq"]
        );
        assert!(plan(Work::Install, "--overwrite").is_err());
        assert!(plan(Work::Remove, "a b").is_err());
    }

    #[test]
    fn reads_what_a_change_would_touch() {
        let (all, download) = targets("libquadmath 170466\ngalculator 176789\n");
        assert_eq!(all, ["libquadmath", "galculator"]);
        assert_eq!(download, 347_255);
        assert_eq!(targets("jq\n"), (vec!["jq".to_owned()], 0));
        assert_eq!(targets(""), (vec![], 0));
        assert_eq!(size(347_255), "340 KB");
        assert_eq!(size(92_704_768), "88.4 MB");
        assert_eq!(size(12), "12 bytes");
    }

    #[test]
    fn says_why_pacman_would_not() {
        let needed = "error: failed to prepare transaction (could not satisfy dependencies)\n\
            :: removing mesa breaks dependency 'mesa' required by aquamarine\n\
            :: removing mesa breaks dependency 'opengl-driver' required by aquamarine\n\
            :: removing mesa breaks dependency 'mesa' required by gst-plugins-bad-libs\n";
        let why =
            "mesa cannot be removed. Other software needs it: aquamarine, gst-plugins-bad-libs.";
        assert_eq!(trouble("mesa", needed), why);
        let crowd: String = (1..=9)
            .map(|n| format!(":: removing x breaks dependency 'x' required by app{n}\n"))
            .collect();
        let many = "x cannot be removed. Other software needs it: app1, app2, app3, app4, app5, app6 and 3 more.";
        assert_eq!(trouble("x", &crowd), many);
        let missing = trouble("nothing", "error: target not found: nothing\n");
        assert_eq!(missing, "nothing is not something this computer knows of.");
        let locked = "error: failed to init transaction (unable to lock database)\nerror: could not lock database: File exists\n";
        let said = failure(Work::Install, "jq", locked);
        assert_eq!(
            said,
            "jq was not installed. failed to init transaction (unable to lock database). could not lock database: File exists"
        );
    }

    #[test]
    fn names_are_plain() {
        assert!(named("firefox") && named("gtk4") && named("libc++") && named("r8168-dkms"));
        assert!(
            !named("") && !named("-Syu") && !named("a b") && !named("../x") && !named("Firefox")
        );
    }

    #[test]
    fn a_program_that_only_came_along_is_told_from_one_the_person_asked_for() {
        let said = "/usr/share/applications/lstopo.desktop is owned by hwloc 2.16.0-1\n\
                    /usr/share/applications/steam.desktop is owned by steam 1.0.0.87-3\n\
                    /usr/share/applications/a is owned by b.desktop is owned by odd 1-1\n";
        let owners = owners(said);
        let file = |name: &str| PathBuf::from("/usr/share/applications").join(name);
        assert_eq!(owners[&file("lstopo.desktop")], "hwloc");
        assert_eq!(owners[&file("a is owned by b.desktop")], "odd");
        // The person's own file, which no package owns, counts as asked for.
        let own = PathBuf::from("/home/someone/.local/share/applications/game.desktop");
        let files = [file("lstopo.desktop"), file("steam.desktop"), own.clone()];
        let asked = asked_for(&files, &owners, "base\nsteam\n");
        assert_eq!(asked, HashSet::from([file("steam.desktop"), own]));
        // Without pacman nothing is known to have come along, so nothing is left out.
        assert_eq!(asked_for(&files, &HashMap::new(), "").len(), 3);
    }
}
