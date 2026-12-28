//! The programs on this computer that are not the desktop's own apps: what
//! pacman or the person installed, each described by a `.desktop` file. The
//! desktop lists them beside its apps and starts them. A program is an
//! ordinary Linux program. It runs with everything the person can do, and
//! none of the limits the desktop puts on its own apps.
use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

/// A program is named by its file, which ends like this. An app of the
/// desktop's own never has a dot in its name, so the two cannot be confused.
pub const ENDING: &str = ".desktop";

/// What this desktop is called where a program says which desktops show it.
const DESKTOPS: [&str; 2] = ["Colibrium", "Hyprland"];

/// Where programs' pictures are looked for under a folder of icons, best first.
const SIZES: [&str; 9] = [
    "64x64", "96x96", "128x128", "48x48", "scalable", "256x256", "72x72", "512x512", "32x32",
];

/// A program the person can start.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// Its file's name, such as `galculator.desktop`.
    pub id: String,
    pub name: String,
    /// One line on what it is for, if it gives one.
    pub about: String,
    /// What to run, argument by argument.
    pub command: Vec<String>,
    /// The name or path of its picture, as the program gives it.
    pub icon: String,
    /// The file that describes it.
    pub file: PathBuf,
}

/// Whether this could be a program's name: a plain file name with the ending.
pub fn named(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+' | b'@');
    id.len() > ENDING.len()
        && id.len() <= 200
        && id.ends_with(ENDING)
        && !id.starts_with('.')
        && id.bytes().all(plain)
}

/// Splits a program's command the way its file writes it: words apart at
/// spaces, with double quotes around a word that holds one.
fn words(exec: &str) -> Option<Vec<String>> {
    let (mut all, mut word, mut open, mut quoted) = (Vec::new(), String::new(), false, false);
    let mut letters = exec.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => (quoted, open) = (!quoted, true),
            '\\' if quoted => word.push(letters.next()?),
            ' ' | '\t' if !quoted => {
                if open {
                    all.push(std::mem::take(&mut word));
                }
                open = false;
            }
            other => {
                word.push(other);
                open = true;
            }
        }
    }
    if open {
        all.push(word);
    }
    (!quoted).then_some(all)
}

/// The command to run a program with nothing to open: the places where its
/// file leaves room for files or addresses are dropped, and its own name,
/// picture and file are filled in where it asks for them.
pub fn command(exec: &str, name: &str, icon: &str, file: &Path) -> Option<Vec<String>> {
    let mut all = Vec::new();
    for word in words(exec)? {
        if word == "%i" {
            if !icon.is_empty() {
                all.extend(["--icon".to_owned(), icon.to_owned()]);
            }
            continue;
        }
        let (mut filled, mut letters) = (String::new(), word.chars());
        while let Some(letter) = letters.next() {
            if letter != '%' {
                filled.push(letter);
                continue;
            }
            match letters.next()? {
                '%' => filled.push('%'),
                'c' => filled.push_str(name),
                'k' => filled.push_str(&file.to_string_lossy()),
                // Files, addresses, and codes that no longer mean anything.
                'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' | 'i' => {}
                _ => return None,
            }
        }
        // A word that was only a place for a file is left out.
        if !filled.is_empty() || !word.contains('%') {
            all.push(filled);
        }
    }
    Some(all).filter(|all| all.first().is_some_and(|program| !program.is_empty()))
}

/// What a program's file says, read from its main part only.
#[derive(Debug, Default, PartialEq)]
struct Entry {
    name: String,
    about: String,
    exec: String,
    icon: String,
    tries: String,
    application: bool,
    /// Set aside by its maker or by the person, or not meant for a list.
    hidden: bool,
    terminal: bool,
    only: Vec<String>,
    not: Vec<String>,
}

fn entry(text: &str) -> Entry {
    let (mut entry, mut inside, mut generic) = (Entry::default(), false, String::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let yes = value == "true";
        let listed = || {
            value
                .split(';')
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect()
        };
        // Names in other languages have a key of their own and are left out.
        match key {
            "Name" => entry.name = value.to_owned(),
            "Comment" => entry.about = value.to_owned(),
            "GenericName" => generic = value.to_owned(),
            "Exec" => entry.exec = value.to_owned(),
            "Icon" => entry.icon = value.to_owned(),
            "TryExec" => entry.tries = value.to_owned(),
            "Type" => entry.application = value == "Application",
            "NoDisplay" | "Hidden" => entry.hidden |= yes,
            "Terminal" => entry.terminal = yes,
            "OnlyShowIn" => entry.only = listed(),
            "NotShowIn" => entry.not = listed(),
            _ => {}
        }
    }
    if entry.about.is_empty() {
        entry.about = generic;
    }
    entry
}

impl Entry {
    /// Whether the person should see it in a list of what they can start.
    /// One that needs a terminal is left out, since the desktop opens none for it yet.
    fn shown(&self) -> bool {
        let here = |names: &[String]| names.iter().any(|name| DESKTOPS.contains(&name.as_str()));
        self.application
            && !self.hidden
            && !self.terminal
            && !self.name.is_empty()
            && (self.only.is_empty() || here(&self.only))
            && !here(&self.not)
    }
}

/// Whether a program its file says to try for is there to run.
fn found(tries: &str) -> bool {
    if tries.is_empty() {
        return true;
    }
    if tries.starts_with('/') {
        return Path::new(tries).is_file();
    }
    let path = env::var("PATH").unwrap_or_else(|_| "/usr/local/bin:/usr/bin".to_owned());
    path.split(':')
        .any(|dir| Path::new(dir).join(tries).is_file())
}

/// Where the person keeps their own programs and pictures.
fn own() -> Option<PathBuf> {
    let set = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    set.filter(|dir| dir.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/share")))
}

/// The folders that hold shared files, the person's own first.
fn shared() -> Vec<PathBuf> {
    let system = ["/usr/local/share", "/usr/share"].map(PathBuf::from);
    own().into_iter().chain(system).collect()
}

/// Every program in these folders that the person can start, by name. A
/// file in an earlier folder stands for any of the same name after it, so a
/// person can change or hide a program the system installed.
pub fn within(folders: &[PathBuf]) -> Vec<Program> {
    let (mut seen, mut all) = (HashSet::new(), Vec::new());
    for folder in folders {
        let files = fs::read_dir(folder.join("applications"))
            .into_iter()
            .flatten();
        let mut files: Vec<PathBuf> = files.flatten().map(|file| file.path()).collect();
        files.sort();
        for file in files {
            let id = file
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if !named(id) || !seen.insert(id.to_owned()) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let entry = entry(&text);
            if !entry.shown() || !found(&entry.tries) {
                continue;
            }
            let Some(command) = command(&entry.exec, &entry.name, &entry.icon, &file) else {
                continue;
            };
            all.push(Program {
                id: id.to_owned(),
                name: entry.name,
                about: entry.about,
                command,
                icon: entry.icon,
                file,
            });
        }
    }
    all.sort_by_cached_key(|program| (program.name.to_lowercase(), program.id.clone()));
    all
}

/// Every program on this computer that the person can start.
pub fn installed() -> Vec<Program> {
    within(&shared())
}

/// The program of this name, if the person can start it.
pub fn find(id: &str) -> Option<Program> {
    let all = if named(id) { installed() } else { Vec::new() };
    all.into_iter().find(|program| program.id == id)
}

/// The file that holds a program's picture, looked for under these folders.
/// Only a picture a page can show is given, and only from where pictures
/// are kept, so a program's file cannot point the desktop at any file it likes.
pub fn picture_within(icon: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let shows = |file: &Path| {
        let kind = file.extension().and_then(|kind| kind.to_str());
        matches!(kind, Some("png" | "svg")) && file.is_file()
    };
    if icon.starts_with('/') {
        let file = Path::new(icon).canonicalize().ok()?;
        let kept = folders.iter().any(|folder| file.starts_with(folder));
        return Some(file).filter(|file| kept && shows(file));
    }
    if icon.is_empty() || icon.starts_with('.') || icon.contains('/') {
        return None;
    }
    let themed = folders.iter().flat_map(|folder| {
        let sized = SIZES
            .iter()
            .map(move |size| folder.join("icons/hicolor").join(size).join("apps"));
        sized.chain([folder.join("pixmaps")])
    });
    themed
        .flat_map(|folder| ["png", "svg"].map(|kind| folder.join(format!("{icon}.{kind}"))))
        .find(|file| shows(file))
}

/// The file that holds a program's picture.
pub fn picture(icon: &str) -> Option<PathBuf> {
    picture_within(icon, &shared())
}

/// The name of the service a program is started in.
pub fn unit(id: &str, moment: u128) -> String {
    let plain = |b: u8| match b.to_ascii_lowercase() {
        b @ (b'a'..=b'z' | b'0'..=b'9') => b as char,
        _ => '-',
    };
    let name = id.strip_suffix(ENDING).unwrap_or(id);
    let name: String = name.bytes().map(plain).collect();
    format!("clbr-program-{name}-{moment}")
}

/// What every program the desktop starts is told, whatever it is built
/// with. Each line is read by one kind of program and passed over by the
/// rest, so the desktop need not know what a program is made of.
pub const TOLD: [(&str, &str); 3] = [
    // Chrome, and what is built on Electron from version 38, ask what kind
    // of session this is. Told nothing they go through XWayland: stretched
    // at any scale but 1, and deaf to the size of text.
    ("XDG_SESSION_TYPE", "wayland"),
    // Electron from 28 to 37 asks this way instead.
    ("ELECTRON_OZONE_PLATFORM_HINT", "auto"),
    // Qt has no dark of its own to fall back on. With this it takes dark or
    // light, and its type, from the settings GTK programs read.
    ("QT_QPA_PLATFORMTHEME", "gtk3"),
];

/// What a Qt program is told when the person set text larger or smaller.
/// Qt reads that setting nowhere, so it is told to draw everything that
/// much larger. Nothing is told at the usual size.
pub fn larger(text: f64) -> Option<String> {
    let text = (text.is_finite().then_some(text)?.clamp(0.5, 3.0) * 100.0).round() / 100.0;
    (text != 1.0).then(|| format!("{text}"))
}

/// What a program that speaks only X is told about the size to draw at.
/// The compositor shows such a program at the screen's own pixels, so that
/// it is sharp, and the program has to do the scaling itself. Nothing here
/// is read by a program that draws on Wayland.
#[derive(Debug, PartialEq)]
pub struct Sized {
    /// Dots to an inch, the way X programs are told a scale: 96 is no scaling.
    pub dots: u32,
    /// Steam reads nothing else, and takes its scale from this alone.
    pub steam: Option<String>,
}

/// What X programs are told at this scale of the monitor.
pub fn sized(scale: f64) -> Sized {
    let scale = if scale.is_finite() {
        scale.clamp(0.5, 8.0)
    } else {
        1.0
    };
    let steam = (scale != 1.0).then(|| format!("{scale}"));
    Sized {
        dots: (96.0 * scale).round() as u32,
        steam,
    }
}

/// Tells the X server the size, which toolkits and browsers that speak X
/// read when they start. It is one line of text and never run. Without
/// `xrdb` nothing is told, and such programs draw small on a dense screen.
pub fn tell(sized: &Sized) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut tool = Command::new("xrdb");
    tool.args(["-nocpp", "-merge"]).stdin(Stdio::piped());
    let Ok(mut tool) = tool.stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return;
    };
    if let Some(mut input) = tool.stdin.take() {
        let _ = writeln!(input, "Xft.dpi: {}", sized.dots);
    }
    // The program starts after this, so it is waited for, but not for long.
    for _ in 0..50 {
        if !matches!(tool.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = tool.kill();
    let _ = tool.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qt_program_is_told_how_much_larger_text_is() {
        assert_eq!(larger(1.0), None);
        assert_eq!(larger(1.25).as_deref(), Some("1.25"));
        assert_eq!(larger(0.9).as_deref(), Some("0.9"));
        assert_eq!(larger(1.004), None);
        // Nothing but a plain number in the range is ever handed on.
        assert_eq!(larger(f64::NAN), None);
        assert_eq!(larger(1e9).as_deref(), Some("3"));
        assert!(TOLD.iter().all(|(name, value)| {
            let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
            name.bytes().all(plain) && value.bytes().all(plain)
        }));
    }

    #[test]
    fn a_program_that_speaks_x_is_told_the_scale() {
        assert_eq!(
            sized(1.0),
            Sized {
                dots: 96,
                steam: None
            }
        );
        assert_eq!(
            sized(1.5),
            Sized {
                dots: 144,
                steam: Some("1.5".to_owned())
            }
        );
        assert_eq!(
            sized(1.25),
            Sized {
                dots: 120,
                steam: Some("1.25".to_owned())
            }
        );
        assert_eq!(sized(2.0).steam.as_deref(), Some("2"));
        // Nothing but a plain number is ever handed on.
        assert_eq!(sized(f64::NAN), sized(1.0));
        assert_eq!(sized(1e9).dots, 768);
    }

    const GALCULATOR: &str = "[Desktop Entry]\nVersion=1.0\nName=Galculator\nName[de]=Rechner\n\
        Comment=Perform simple and scientific calculations\nExec=galculator\nIcon=galculator\n\
        Terminal=false\nType=Application\nCategories=Utility;\n";

    fn folder(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("clbr-programs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("applications")).unwrap();
        dir
    }

    #[test]
    fn names_are_plain_files_with_the_ending() {
        for good in [
            "galculator.desktop",
            "com.mitchellh.ghostty.desktop",
            "a.desktop",
        ] {
            assert!(named(good), "{good}");
        }
        for bad in [
            ".desktop",
            ".hidden.desktop",
            "../x.desktop",
            "a/b.desktop",
            "galculator",
            "a b.desktop",
            "",
        ] {
            assert!(!named(bad), "{bad}");
        }
    }

    #[test]
    fn reads_the_main_part_only() {
        let read = entry(&format!(
            "{GALCULATOR}\n[Desktop Action new]\nName=New Window\nExec=other\n"
        ));
        assert_eq!(read.name, "Galculator");
        assert_eq!(read.about, "Perform simple and scientific calculations");
        assert_eq!(read.exec, "galculator");
        assert!(read.shown());
        let generic = entry(
            "[Desktop Entry]\nType=Application\nName=Files\nGenericName=File manager\nExec=files\n",
        );
        assert_eq!(generic.about, "File manager");
    }

    #[test]
    fn leaves_out_what_is_not_for_a_list() {
        let with = |more: &str| entry(&format!("{GALCULATOR}{more}\n")).shown();
        assert!(with(""));
        for hidden in [
            "NoDisplay=true",
            "Hidden=true",
            "Terminal=true",
            "OnlyShowIn=GNOME;KDE;",
            "NotShowIn=Hyprland;",
        ] {
            assert!(!with(hidden), "{hidden}");
        }
        assert!(with("OnlyShowIn=GNOME;Hyprland;"));
        assert!(with("NotShowIn=GNOME;"));
        assert!(
            !entry("[Desktop Entry]\nType=Link\nName=A page\nURL=https://example.com\n").shown()
        );
    }

    #[test]
    fn a_command_runs_with_nothing_to_open() {
        let file = Path::new("/usr/share/applications/x.desktop");
        let run = |exec: &str| command(exec, "Name Here", "pic", file);
        assert_eq!(run("galculator").unwrap(), ["galculator"]);
        assert_eq!(
            run("ghostty --gtk-single-instance=true").unwrap(),
            ["ghostty", "--gtk-single-instance=true"]
        );
        assert_eq!(run("firefox %u").unwrap(), ["firefox"]);
        assert_eq!(
            run("viewer --file=%f --all %F").unwrap(),
            ["viewer", "--file=", "--all"]
        );
        assert_eq!(
            run(r#""/opt/My App/run" --title "%c" %i 100%%"#).unwrap(),
            [
                "/opt/My App/run",
                "--title",
                "Name Here",
                "--icon",
                "pic",
                "100%"
            ]
        );
        assert_eq!(
            run(r#"sh -c "echo \"hi\" \$HOME""#).unwrap(),
            ["sh", "-c", r#"echo "hi" $HOME"#]
        );
        assert_eq!(
            run("tool %k").unwrap(),
            ["tool", "/usr/share/applications/x.desktop"]
        );
        assert_eq!(run(r#"tool """#).unwrap(), ["tool", ""]);
        for broken in ["", "   ", "%f", "tool %q", r#"tool "open"#, "tool %"] {
            assert_eq!(run(broken), None, "{broken}");
        }
    }

    #[test]
    fn lists_what_can_be_started_and_lets_the_person_hide_one() {
        let (own, system) = (folder("own"), folder("system"));
        let put = |dir: &Path, name: &str, text: &str| {
            fs::write(dir.join("applications").join(name), text).unwrap()
        };
        put(&system, "galculator.desktop", GALCULATOR);
        put(
            &system,
            "zed.desktop",
            "[Desktop Entry]\nType=Application\nName=apple\nExec=zed %F\nTryExec=/nowhere/zed\n",
        );
        put(
            &system,
            "term.desktop",
            "[Desktop Entry]\nType=Application\nName=Term\nExec=term\nIcon=term\n",
        );
        put(&system, "notes.txt", GALCULATOR);
        let both = [own.clone(), system.clone()];
        let names = |all: Vec<Program>| {
            all.into_iter()
                .map(|program| program.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(within(&both)), ["Galculator", "Term"]);
        let first = &within(&both)[0];
        assert_eq!(
            (first.id.as_str(), first.icon.as_str()),
            ("galculator.desktop", "galculator")
        );
        assert_eq!(first.command, ["galculator"]);
        // The person's own file of the same name stands for the system's.
        put(
            &own,
            "term.desktop",
            "[Desktop Entry]\nType=Application\nName=Term\nExec=term\nHidden=true\n",
        );
        put(
            &own,
            "galculator.desktop",
            &GALCULATOR.replace("Name=Galculator", "Name=Sums"),
        );
        assert_eq!(names(within(&both)), ["Sums"]);
        for dir in both {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_picture_comes_only_from_where_pictures_are_kept() {
        let (shared, other) = (folder("pictures"), folder("elsewhere"));
        let small = shared.join("icons/hicolor/48x48/apps");
        let large = shared.join("icons/hicolor/128x128/apps");
        for dir in [&small, &large, &shared.join("pixmaps")] {
            fs::create_dir_all(dir).unwrap();
        }
        for file in [
            small.join("calc.png"),
            large.join("calc.png"),
            shared.join("pixmaps/old.svg"),
            shared.join("pixmaps/odd.xpm"),
        ] {
            fs::write(file, "x").unwrap();
        }
        fs::write(other.join("secret.png"), "x").unwrap();
        let folders = [shared.clone()];
        let at = |icon: &str| picture_within(icon, &folders);
        assert_eq!(at("calc"), Some(large.join("calc.png")));
        assert_eq!(at("old"), Some(shared.join("pixmaps/old.svg")));
        assert_eq!(at("odd"), None);
        assert_eq!(at("missing"), None);
        for sly in ["", "../pixmaps/old", ".hidden", "a/b"] {
            assert_eq!(at(sly), None, "{sly}");
        }
        let whole = small.join("calc.png").canonicalize().unwrap();
        assert_eq!(at(whole.to_str().unwrap()), Some(whole));
        assert_eq!(at(other.join("secret.png").to_str().unwrap()), None);
        let around = shared
            .join("pixmaps/../../")
            .join(other.file_name().unwrap())
            .join("secret.png");
        assert_eq!(at(around.to_str().unwrap()), None);
        for dir in [shared, other] {
            fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_service_is_named_after_the_program() {
        assert_eq!(
            unit("com.mitchellh.ghostty.desktop", 7),
            "clbr-program-com-mitchellh-ghostty-7"
        );
        assert_eq!(unit("Galculator.desktop", 12), "clbr-program-galculator-12");
    }
}
