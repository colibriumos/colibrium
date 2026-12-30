//! What a program that is not the desktop's own is started in. Such a
//! program runs as the person, so without this it could rewrite the
//! desktop's files and the saved answers about access, ask the service
//! manager or the compositor to run a command, type for the person and read
//! the screen. Wrapped, it sees the computer as before, except:
//!
//! - the desktop's files, its saved state, and the person's settings for
//!   the service manager are read-only;
//! - the session's folder is the program's own, and holds only a filtered
//!   session bus, the sound sockets, and a display socket on which the
//!   compositor withholds what a held-apart program should not have;
//! - the system bus answers, with no service behind it;
//! - the other processes are out of view.
//!
//! It does not keep the program from the person's own files. A program can
//! still write a file that something else runs later, such as the shell's
//! start file.
use crate::{
    look,
    place::{self, Kind},
    programs::{ENDING, Program},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// The terminals the desktop knows. A terminal is the person's own tool to
/// run the computer with, and `sudo` cannot work inside the wrapper, so
/// these start as they always did.
const PLAIN: [&str; 7] = [
    "com.mitchellh.ghostty.desktop",
    "foot.desktop",
    "kitty.desktop",
    "Alacritty.desktop",
    "org.wezfurlong.wezterm.desktop",
    "org.gnome.Console.desktop",
    "org.gnome.Ptyxis.desktop",
];

/// Where the system keeps programs' files. Only root writes there.
const SYSTEM: [&str; 2] = ["/usr/share/applications", "/usr/local/share/applications"];

/// The folder, among the person's settings and among what they installed,
/// that says who answers a program asking the system for something.
const PORTALS: &str = "xdg-desktop-portal";

/// Where, among one start's own files, the views lie that hold folders in place.
const HELD: &str = "held";

/// The system bus, where a program looks for it.
const SYSTEM_BUS: &str = "/run/dbus/system_bus_socket";

/// What a wrapped program may talk to on the session bus: notifications,
/// the portals, the file manager's "show this file", the person's GTK
/// settings, and the service GTK reads folders through. None runs a
/// command for its caller.
const TALKS: [&str; 5] = [
    "org.freedesktop.Notifications",
    "org.freedesktop.portal.*",
    "org.freedesktop.FileManager1",
    "ca.desrt.dconf",
    "org.gtk.vfs.*",
];

/// The one call a wrapped program may make to the desktop itself: asking
/// for a file to be opened in one of the desktop's own apps
/// ([`crate::files`]). The name is seen, and nothing but this call on it
/// is let through.
const DOOR: (&str, &str) = (
    "dev.colibrium.Open",
    "dev.colibrium.Open.File@/dev/colibrium/Open",
);

/// Names a program holds on the session bus that its file's name does not
/// say. Each is its maker's own corner of the bus, which nothing else
/// uses, so holding it gives the program nothing of the desktop's or of
/// another program's. Steam starts its own helper under such a name, and
/// ends at once when it is refused it.
const HOLDS: [(&str, &str); 1] = [("steam.desktop", "com.steampowered.*")];

/// Names any program may hold. This is the one family a player of music or
/// video takes so that the keys for sound and a bar can find it. Nothing
/// trusts a name there, and a player such as VLC ends at once without it.
const OPEN: [&str; 1] = ["org.mpris.MediaPlayer2.*"];

/// Corners of the session bus where the desktop, the portals and the
/// system's own services are found. A program's file is called whatever
/// its maker likes, so no file's name gives a program a name in these.
const KEPT: [&str; 5] = [
    "org.freedesktop",
    "dev.colibrium",
    "org.gtk.vfs",
    "ca.desrt.dconf",
    "org.a11y",
];

/// Whether a name is in one of the kept corners, or would take one whole.
fn kept(name: &str) -> bool {
    let within = |inner: &str, outer: &str| {
        inner == outer
            || inner
                .strip_prefix(outer)
                .is_some_and(|rest| rest.starts_with('.'))
    };
    KEPT.iter()
        .any(|corner| within(name, corner) || within(corner, name))
}

/// The name a program was refused on the session bus, read from a line of
/// what the filter writes. Only a refusal to hold a name counts, and only a
/// name that is written the way bus names are.
pub fn refused(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("Filtering message due to arg0 ")?;
    let (name, policy) = rest.split_once(", policy: ")?;
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
    let fits = !name.is_empty() && name.len() <= 120 && name.bytes().all(plain);
    (fits && policy.ends_with("(required 3)")).then_some(name)
}

/// The start a process belongs to, from what the kernel says of its group
/// in `/proc/<pid>/cgroup`: the name of the unit the desktop started it in.
/// A process the desktop did not start as a program belongs to none.
pub fn group(cgroup: &str) -> Option<&str> {
    let path = cgroup.lines().find_map(|line| line.strip_prefix("0::"))?;
    let unit = path.trim_end().rsplit('/').next()?;
    (unit.starts_with("clbr-program-") && unit.ends_with(".service")).then_some(unit)
}

/// Whether a program's first process ended badly, from what systemd shows
/// of `MainPID`, `ExecMainCode` and `ExecMainStatus`. Nothing while it is
/// still running, or when systemd says too little to tell.
pub fn failed(shown: &str) -> Option<bool> {
    let number = |name: &str| {
        let line = shown.lines().find_map(|line| line.strip_prefix(name))?;
        line.strip_prefix('=')?.trim().parse::<i64>().ok()
    };
    let (running, how, status) = (
        number("MainPID")?,
        number("ExecMainCode")?,
        number("ExecMainStatus")?,
    );
    // 1 is "it ended by itself". Anything else that is not 0 is a signal.
    (running == 0 && how != 0).then_some(how != 1 || status != 0)
}

/// Whether a program starts without the wrapper: a terminal the desktop
/// knows, and only when its file is the system's. A file of that name in
/// the person's own folder could have been put there by any program, so
/// what it starts is wrapped.
pub fn plain(program: &Program) -> bool {
    let system = SYSTEM.iter().any(|folder| program.file.starts_with(folder));
    system && PLAIN.contains(&program.id.as_str())
}

/// The name a program may hold on the session bus: its file's name, when
/// that is written the way bus names are. Many programs take that name to
/// tell a second start from the first, and end if they are refused it.
pub fn name(id: &str) -> Option<String> {
    let name = id.strip_suffix(ENDING)?;
    let part = |part: &str| {
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
        part.bytes().all(plain) && part.bytes().next().is_some_and(|b| !b.is_ascii_digit())
    };
    let written = name.len() <= 200 && name.contains('.') && name.split('.').all(part);
    (written && !kept(name)).then(|| name.to_owned())
}

/// The folders and sockets one start of a program is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    /// The session's folder, where a program looks for its display and bus.
    pub run: PathBuf,
    /// This start's own sockets: `bus`, `system` and `display`.
    pub mine: PathBuf,
    /// The program's own session folder, the same at every start of it, so
    /// a second start finds the first.
    pub kept: PathBuf,
    /// What the program may read and not write.
    pub guarded: Vec<PathBuf>,
    /// What it may write though it lies in one of those.
    pub open: Vec<PathBuf>,
    /// What it sees as empty folders.
    pub hidden: Vec<PathBuf>,
    /// The folders above those, which it may not move or take away.
    pub held: Vec<PathBuf>,
    /// The display's name inside, such as `wayland-1`.
    pub display: String,
}

impl Places {
    /// The places for one start of a program, in the folder `mine`.
    pub fn new(run: &Path, mine: &Path, id: &str, display: &str, guard: Guard) -> Self {
        Self {
            run: run.to_owned(),
            mine: mine.to_owned(),
            kept: place::lasting(run, "programs").join(id),
            guarded: guard.closed,
            open: guard.open,
            hidden: guard.hidden,
            held: guard.held,
            display: display.to_owned(),
        }
    }
}

/// What every wrapped program is kept from writing, and what it may write
/// all the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Guard {
    pub closed: Vec<PathBuf>,
    pub open: Vec<PathBuf>,
    /// What it may not even read.
    pub hidden: Vec<PathBuf>,
    /// The folders above all of those, inside the person's own folder.
    /// The program writes in them as before, and may not move one or take
    /// it away: with a folder above moved aside and a new one made in its
    /// place, everything under it would be the program's to write.
    pub held: Vec<PathBuf>,
}

/// The folders between `home` and each of `kept`, without `home`, without
/// what is kept itself, and each of them once.
fn above(home: &Path, kept: &[&PathBuf]) -> Vec<PathBuf> {
    let mut all = BTreeSet::new();
    for place in kept.iter().filter(|place| place.starts_with(home)) {
        let inside = place.ancestors().skip(1);
        all.extend(
            inside
                .take_while(|folder| *folder != home)
                .map(Path::to_owned),
        );
    }
    all.retain(|folder| !kept.contains(&folder));
    all.into_iter().collect()
}

/// What a wrapped program may read and not write: the desktop's own files
/// first, which are its programs and what comes with them, then
/// everything the desktop keeps for the person, which is what
/// they chose, what this computer remembers and what they installed, and
/// last their settings for the service manager, which runs what they name
/// at every login. A program that could write the person's choices could
/// give itself a shortcut or take the screen's lock away.
///
/// Three more folders say what the session starts when it is asked for a
/// name: the services of the session bus, and who answers when a program
/// asks the system for a file to open. The session starts those outside
/// any wrapper, so a program that could write there would run whatever it
/// likes the next time anyone picks a file.
///
/// One folder among the choices stays open: the person's own themes. A
/// theme is values and nothing else, read with care, and the person writes
/// one in any editor they like, which is a wrapped program too.
///
/// Two folders it sees as empty: where each website shown as an app keeps
/// its sign-in, and what that site's pages left in the cache. A program
/// that read them could be the person on that site.
///
/// `said` gives what the session says of a name. `None` when it does not
/// say where the person's folders are.
pub fn guard(desktop: &Path, said: impl Fn(&str) -> Option<OsString>) -> Option<Guard> {
    let settings = place::theirs(Kind::Choices, &said)?;
    let data = place::theirs(Kind::Data, &said)?;
    let choices = place::folder(Kind::Choices, &said)?;
    let mut closed = vec![desktop.to_owned()];
    let shared = place::shared_of(desktop);
    if shared != desktop {
        closed.push(shared);
    }
    closed.extend([
        choices.clone(),
        place::folder(Kind::State, &said)?,
        place::folder(Kind::Data, &said)?,
        settings.join("systemd"),
        settings.join("environment.d"),
        settings.join(PORTALS),
        data.join(PORTALS),
        data.join("dbus-1"),
    ]);
    let sites = crate::site::FOLDER;
    let hidden = vec![
        place::folder(Kind::State, &said)?.join(sites),
        place::folder(Kind::Cache, &said)?.join(sites),
    ];
    // A session that does not say where the person's own folder is has
    // said where each of the others is, and those are held as they are.
    let home = said("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute());
    let kept: Vec<&PathBuf> = closed.iter().chain(&hidden).collect();
    let held = home.map_or_else(Vec::new, |home| above(&home, &kept));
    Some(Guard {
        open: vec![choices.join(look::THEIRS)],
        hidden,
        held,
        closed,
    })
}

/// The folder one start's sockets are in, named for the service it runs in.
pub fn folder(run: &Path, unit: &str) -> PathBuf {
    place::lasting(run, "wrap").join(unit)
}

/// What `xdg-dbus-proxy` is run with: the session bus let through for a few
/// names, and the system bus for none. `ready` is the descriptor it writes
/// to once both answer, and it ends when the other end of that is closed.
pub fn proxy(places: &Places, id: &str, session: &str, ready: i32) -> Vec<OsString> {
    let mut all: Vec<OsString> = vec![format!("--fd={ready}").into(), session.into()];
    all.push(places.mine.join("bus").into());
    all.push("--filter".into());
    // What it refuses is written out, so that the person can be told when a
    // program ends over it.
    all.push("--log".into());
    all.extend(TALKS.iter().map(|name| format!("--talk={name}").into()));
    all.push(format!("--see={}", DOOR.0).into());
    all.push(format!("--call={}={}", DOOR.0, DOOR.1).into());
    all.extend(OPEN.iter().map(|name| format!("--own={name}").into()));
    if let Some(name) = name(id) {
        all.push(format!("--own={name}").into());
        all.push(format!("--own={name}.*").into());
    }
    let held = HOLDS.iter().filter(|(program, _)| *program == id);
    all.extend(held.map(|(_, name)| format!("--own={name}").into()));
    all.push(format!("unix:path={SYSTEM_BUS}").into());
    all.push(places.mine.join("system").into());
    all.push("--filter".into());
    all
}

/// What `bwrap` is run with. `lasts` is a descriptor it keeps open for as
/// long as any process of the program runs.
pub fn sandbox(places: &Places, lasts: i32, command: &[OsString]) -> Vec<OsString> {
    let Places {
        run,
        mine,
        kept,
        guarded,
        open,
        hidden,
        held,
        display,
    } = places;
    let mut all: Vec<OsString> = Vec::new();
    let mut add = |words: &[&dyn AsRef<std::ffi::OsStr>]| {
        all.extend(words.iter().map(|word| word.as_ref().to_owned()));
    };
    add(&[&"--dev-bind", &"/", &"/"]);
    // Its own processes only, so it cannot reach files as another process sees them.
    add(&[&"--unshare-pid", &"--proc", &"/proc"]);
    for place in guarded {
        add(&[&"--ro-bind", place, place]);
    }
    // After what holds them, so these are the folders as they are.
    for place in open {
        add(&[&"--bind", place, place]);
    }
    // An empty folder of the program's own lies over each of these.
    for place in hidden {
        add(&[&"--tmpfs", place]);
    }
    // A folder that something is mounted on cannot be moved or taken
    // away, by whatever path it is reached. So each folder above a guarded
    // one gets an empty folder mounted on it, and not where the program
    // sees it: in a second view of the folder it lies in, which nothing
    // can be written through. Where the program sees it nothing changes,
    // and a file still moves in and out of it in one step, as the trash
    // needs. The views lie in the session's folder, which the program's
    // own is put over next, so it reaches none of them.
    let views = mine.join(HELD);
    add(&[&"--tmpfs", &views]);
    let mut lie: BTreeMap<&Path, Vec<&OsStr>> = BTreeMap::new();
    for folder in held {
        if let (Some(parent), Some(name)) = (folder.parent(), folder.file_name()) {
            lie.entry(parent).or_default().push(name);
        }
    }
    for (at, (parent, names)) in lie.iter().enumerate() {
        let view = views.join(at.to_string());
        add(&[&"--ro-bind", parent, &view]);
        for name in names {
            add(&[&"--tmpfs", &view.join(name)]);
        }
    }
    // The session's folder holds the compositor's own socket, the service
    // manager's, and other apps' helpers. The program gets one of its own.
    add(&[&"--bind", kept, run]);
    add(&[&"--bind", &mine.join("bus"), &run.join("bus")]);
    add(&[&"--bind", &mine.join("display"), &run.join(display)]);
    add(&[&"--bind", &mine.join("system"), &SYSTEM_BUS]);
    for sound in ["pipewire-0", "pulse"] {
        add(&[&"--ro-bind-try", &run.join(sound), &run.join(sound)]);
    }
    add(&[&"--setenv", &"WAYLAND_DISPLAY", display]);
    let bus = format!("unix:path={}", run.join("bus").display());
    add(&[&"--setenv", &"DBUS_SESSION_BUS_ADDRESS", &bus]);
    add(&[&"--sync-fd", &lasts.to_string(), &"--"]);
    all.extend(command.iter().cloned());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_which_start_a_process_belongs_to() {
        let mine = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-program-steam-1798428276874.service\n";
        assert_eq!(
            group(mine),
            Some("clbr-program-steam-1798428276874.service")
        );
        // The desktop's own apps and the session are not a program's start.
        let app = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-app-software-159305.service\n";
        assert_eq!(group(app), None);
        assert_eq!(
            group("0::/user.slice/user-1000.slice/session-3.scope\n"),
            None
        );
        assert_eq!(group(""), None);
        // A name that only holds the words does not count.
        assert_eq!(group("0::/app.slice/not-clbr-program-x.service\n"), None);
        assert_eq!(group("0::/app.slice/clbr-program-x.service/inner\n"), None);
    }

    #[test]
    fn reads_whether_a_program_ended_badly() {
        let shown = |pid, how, status| {
            format!("MainPID={pid}\nExecMainCode={how}\nExecMainStatus={status}\n")
        };
        assert_eq!(failed(&shown(0, 1, 0)), Some(false));
        assert_eq!(failed(&shown(0, 1, 3)), Some(true));
        // Ended by a signal.
        assert_eq!(failed(&shown(0, 2, 15)), Some(true));
        // Still running, or never ended.
        assert_eq!(failed(&shown(4321, 0, 0)), None);
        assert_eq!(failed(&shown(0, 0, 0)), None);
        assert_eq!(failed("MainPID=0\n"), None);
        assert_eq!(failed("nonsense"), None);
    }

    fn program(id: &str, file: &str) -> Program {
        Program {
            id: id.to_owned(),
            name: "A program".to_owned(),
            about: String::new(),
            command: vec!["true".to_owned()],
            icon: String::new(),
            file: PathBuf::from(file),
        }
    }

    fn places() -> Places {
        let said = |name: &str| (name == "HOME").then(|| OsString::from("/home/ada"));
        Places::new(
            Path::new("/run/user/1000"),
            Path::new("/run/user/1000/clbr-wrap/clbr-program-chrome-7"),
            "google-chrome.desktop",
            "wayland-1",
            guard(Path::new("/usr/lib/colibrium"), said).unwrap(),
        )
    }

    fn words(all: &[OsString]) -> Vec<String> {
        all.iter()
            .map(|word| word.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn only_a_known_terminal_from_the_system_starts_plain() {
        let system = "/usr/share/applications/";
        assert!(plain(&program(
            "foot.desktop",
            &format!("{system}foot.desktop")
        )));
        // The same name, put in the person's own folder by anyone.
        let own = "/home/ada/.local/share/applications/foot.desktop";
        assert!(!plain(&program("foot.desktop", own)));
        let chrome = format!("{system}google-chrome.desktop");
        assert!(!plain(&program("google-chrome.desktop", &chrome)));
        // A folder that only starts like the system's.
        let near = "/usr/share/applications-of-mine/foot.desktop";
        assert!(!plain(&program("foot.desktop", near)));
    }

    #[test]
    fn a_program_may_hold_its_own_name_on_the_bus() {
        let named = |id| name(id);
        assert_eq!(
            named("org.gnome.Nautilus.desktop").as_deref(),
            Some("org.gnome.Nautilus")
        );
        assert_eq!(
            named("com.mitchellh.ghostty.desktop").as_deref(),
            Some("com.mitchellh.ghostty")
        );
        // Not written the way bus names are.
        for id in [
            "galculator.desktop",
            "org.7zip.desktop",
            "a..b.desktop",
            "org.x+y.desktop",
            "org.gnome.Nautilus",
        ] {
            assert_eq!(named(id), None, "{id}");
        }
        // A file called after the desktop's or the system's own services
        // gives nothing, and neither does one called after a whole corner.
        for id in [
            "org.freedesktop.secrets.desktop",
            "org.freedesktop.portal.Desktop.desktop",
            "org.freedesktop.desktop",
            "dev.colibrium.agent.desktop",
            "dev.colibrium.desktop",
            "org.gtk.vfs.Daemon.desktop",
            "org.gtk.desktop",
            "ca.desrt.dconf.desktop",
            "ca.desrt.desktop",
            "org.a11y.Bus.desktop",
        ] {
            assert_eq!(named(id), None, "{id}");
        }
        // A name that only begins like a kept one is the program's own.
        assert!(named("org.freedesktopish.App.desktop").is_some());
        assert!(named("org.gtk.Demo4.desktop").is_some());
    }

    #[test]
    fn reads_the_name_a_program_was_refused() {
        let line =
            "Filtering message due to arg0 org.featherpad.FeatherPad, policy: 0 (required 3)";
        assert_eq!(refused(line), Some("org.featherpad.FeatherPad"));
        // Being kept from talking to a name, or from seeing it, is not this.
        for line in [
            "Filtering message due to arg0 org.a11y.Bus, policy: 0 (required 1)",
            "C5: -> org.freedesktop.DBus call org.freedesktop.DBus.RequestName at /org/freedesktop/DBus",
            "*HIDDEN* (ping)",
            "",
        ] {
            assert_eq!(refused(line), None, "{line}");
        }
        // What a program asked for is not put before the person as it came.
        let odd = "Filtering message due to arg0 a<b>\u{1b}[31m, policy: 0 (required 3)";
        assert_eq!(refused(odd), None);
        let long = format!(
            "Filtering message due to arg0 {}, policy: 0 (required 3)",
            "a.".repeat(80)
        );
        assert_eq!(refused(&long), None);
    }

    #[test]
    fn the_desktop_what_it_keeps_and_what_starts_at_login_are_read_only() {
        let all = words(&sandbox(
            &places(),
            5,
            &["chrome".into(), "--new-window".into()],
        ));
        for place in [
            "/usr/lib/colibrium",
            "/usr/share/colibrium",
            "/home/ada/.config/colibrium",
            "/home/ada/.local/state/colibrium",
            "/home/ada/.local/share/colibrium",
            "/home/ada/.config/systemd",
            "/home/ada/.config/environment.d",
            // What the session starts for a name, outside any wrapper.
            "/home/ada/.config/xdg-desktop-portal",
            "/home/ada/.local/share/xdg-desktop-portal",
            "/home/ada/.local/share/dbus-1",
        ] {
            let at = all.iter().position(|word| word == place).expect(place);
            assert_eq!(all[at - 1], "--ro-bind", "{place}");
            assert_eq!(all[at + 1], place);
        }
        // The person's own themes are theirs to write, in any editor. The
        // folder is opened after the one it lies in is closed.
        let themes = "/home/ada/.config/colibrium/themes";
        let at = all.iter().position(|word| word == themes).expect(themes);
        assert_eq!(
            (all[at - 1].as_str(), all[at + 1].as_str()),
            ("--bind", themes)
        );
        let closed = all
            .iter()
            .position(|word| word == "/home/ada/.config/colibrium");
        assert!(closed.unwrap() < at);
        // Nothing else among the choices is opened.
        let opened = all.iter().enumerate().filter(|(at, word)| {
            word.as_str() == "--bind" && all[at + 1].starts_with("/home/ada/")
        });
        assert_eq!(opened.count(), 1);
        // Where websites keep their sign-in is covered, after the folder
        // it lies in was closed, and so is what their pages left behind.
        for sites in [
            "/home/ada/.local/state/colibrium/sites",
            "/home/ada/.cache/colibrium/sites",
        ] {
            let at = all.iter().position(|word| word == sites).expect(sites);
            assert_eq!(all[at - 1], "--tmpfs", "{sites}");
        }
        let state = all
            .iter()
            .position(|word| word == "/home/ada/.local/state/colibrium");
        let covered = all
            .iter()
            .position(|word| word == "/home/ada/.local/state/colibrium/sites");
        assert!(state.unwrap() < covered.unwrap());
        assert_eq!(
            &all[all.len() - 5..],
            ["--sync-fd", "5", "--", "chrome", "--new-window"]
        );
    }

    #[test]
    fn the_folders_above_what_is_guarded_are_held_in_place() {
        let places = places();
        let held: Vec<_> = places.held.iter().map(|at| at.to_str().unwrap()).collect();
        // Each folder between the person's own and a guarded one, and none
        // that is guarded itself: those have a mount on them already.
        assert_eq!(
            held,
            [
                "/home/ada/.cache",
                "/home/ada/.cache/colibrium",
                "/home/ada/.config",
                "/home/ada/.local",
                "/home/ada/.local/share",
                "/home/ada/.local/state",
            ]
        );
        let all = words(&sandbox(&places, 5, &["chrome".into()]));
        let views = "/run/user/1000/clbr-wrap/clbr-program-chrome-7/held";
        let begin = all.iter().position(|word| word == views).expect(views);
        assert_eq!(all[begin - 1], "--tmpfs");
        // The views are made of the folders as the program sees them, so
        // what is hidden there is hidden in a view too.
        let hidden = "/home/ada/.cache/colibrium/sites";
        assert!(all.iter().position(|word| word == hidden).unwrap() < begin);
        let lie = [
            ("/home/ada", vec![".cache", ".config", ".local"]),
            ("/home/ada/.cache", vec!["colibrium"]),
            ("/home/ada/.local", vec!["share", "state"]),
        ];
        let mut last = begin;
        for (at, (parent, names)) in lie.iter().enumerate() {
            let view = format!("{views}/{at}");
            let bound = all.iter().position(|word| *word == view).expect(&view);
            // Nothing is written through a view.
            assert_eq!(
                (all[bound - 2].as_str(), all[bound - 1].as_str()),
                ("--ro-bind", *parent)
            );
            for name in names {
                let on = format!("{view}/{name}");
                let put = all.iter().position(|word| *word == on).expect(&on);
                assert_eq!(all[put - 1], "--tmpfs");
                assert!(put > bound);
                last = last.max(put);
            }
        }
        // The program's own session folder is put over the session's after
        // that, and the views lie under it.
        let run = all
            .windows(3)
            .position(|three| three[0] == "--bind" && three[2] == "/run/user/1000");
        assert!(run.unwrap() > last);
        // Where the program sees a held folder, nothing is mounted on it:
        // a file moves in and out of it in one step.
        for folder in &held {
            let on = all.windows(3).any(|three| {
                (three[0] == "--tmpfs" && three[1] == *folder)
                    || (three[0].ends_with("bind") && three[2] == *folder)
            });
            assert!(!on, "{folder}");
        }
    }

    #[test]
    fn what_is_kept_follows_where_the_session_says_the_folders_are() {
        let said = |name: &str| {
            let at = match name {
                "HOME" => "/home/ada",
                "XDG_CONFIG_HOME" => "/data/settings",
                "XDG_STATE_HOME" => "relative",
                _ => return None,
            };
            Some(OsString::from(at))
        };
        let guard = guard(Path::new("/usr/lib/colibrium"), said).unwrap();
        let closed: Vec<_> = guard
            .closed
            .iter()
            .map(|place| place.to_str().unwrap())
            .collect();
        assert_eq!(
            closed,
            [
                "/usr/lib/colibrium",
                "/usr/share/colibrium",
                "/data/settings/colibrium",
                "/home/ada/.local/state/colibrium",
                "/home/ada/.local/share/colibrium",
                "/data/settings/systemd",
                "/data/settings/environment.d",
                "/data/settings/xdg-desktop-portal",
                "/home/ada/.local/share/xdg-desktop-portal",
                "/home/ada/.local/share/dbus-1",
            ]
        );
        assert_eq!(guard.open, [Path::new("/data/settings/colibrium/themes")]);
        assert_eq!(
            guard.hidden,
            [
                Path::new("/home/ada/.local/state/colibrium/sites"),
                Path::new("/home/ada/.cache/colibrium/sites")
            ]
        );
        // Folders that lie outside the person's own folder are held by
        // whoever owns what is above them, and not by a mount.
        assert_eq!(
            guard.held,
            [
                Path::new("/home/ada/.cache"),
                Path::new("/home/ada/.cache/colibrium"),
                Path::new("/home/ada/.local"),
                Path::new("/home/ada/.local/share"),
                Path::new("/home/ada/.local/state"),
            ]
        );
        // With no folder of the person's known, nothing can be kept, and
        // the program is not started.
        assert_eq!(
            super::guard(Path::new("/usr/lib/colibrium"), |_| None),
            None
        );
    }

    #[test]
    fn the_program_gets_a_session_folder_of_its_own() {
        let all = words(&sandbox(&places(), 5, &["chrome".into()]));
        let bound = |to: &str| {
            let at = all.iter().rposition(|word| word == to).expect(to);
            (all[at - 2].clone(), all[at - 1].clone())
        };
        let mine = "/run/user/1000/clbr-wrap/clbr-program-chrome-7";
        let kept = "/run/user/1000/clbr-programs/google-chrome.desktop";
        assert_eq!(
            bound("/run/user/1000"),
            ("--bind".to_owned(), kept.to_owned())
        );
        assert_eq!(
            bound("/run/user/1000/bus"),
            ("--bind".to_owned(), format!("{mine}/bus"))
        );
        let display = bound("/run/user/1000/wayland-1");
        assert_eq!(display, ("--bind".to_owned(), format!("{mine}/display")));
        assert_eq!(
            bound(SYSTEM_BUS),
            ("--bind".to_owned(), format!("{mine}/system"))
        );
        // Its folder comes before what is put inside it.
        let folder = all.iter().position(|word| word == kept).unwrap();
        let inside = all
            .iter()
            .position(|word| word == &format!("{mine}/bus"))
            .unwrap();
        assert!(folder < inside);
        assert!(all.contains(&"--unshare-pid".to_owned()));
    }

    fn let_through_any(all: &[String], name: &str) -> bool {
        all.iter().any(|word| word.contains(name))
    }

    #[test]
    fn the_buses_are_filtered() {
        let all = words(&proxy(
            &places(),
            "org.gnome.Nautilus.desktop",
            "unix:path=/run/user/1000/bus",
            7,
        ));
        assert_eq!(all[..2], ["--fd=7", "unix:path=/run/user/1000/bus"]);
        // Each bus is followed by its socket and then filtered.
        assert_eq!(all.iter().filter(|word| *word == "--filter").count(), 2);
        assert_eq!(all[all.len() - 3], format!("unix:path={SYSTEM_BUS}"));
        assert_eq!(all[all.len() - 1], "--filter");
        assert!(all.contains(&"--own=org.gnome.Nautilus".to_owned()));
        // Steam holds its maker's names, on the session bus only. No other program does.
        assert!(!let_through_any(&all, "steampowered"));
        let steam = words(&proxy(
            &places(),
            "steam.desktop",
            "unix:path=/run/user/1000/bus",
            7,
        ));
        let held = steam
            .iter()
            .position(|word| word == "--own=com.steampowered.*");
        let system = steam.iter().position(|word| word.contains(SYSTEM_BUS));
        assert!(held.unwrap() < system.unwrap());
        let owns = |all: &[String]| -> Vec<String> {
            let own = all.iter().filter(|word| word.starts_with("--own="));
            own.cloned().collect()
        };
        assert_eq!(
            owns(&steam),
            ["--own=org.mpris.MediaPlayer2.*", "--own=com.steampowered.*"]
        );
        // Every program may hold a player's name, and its own. No more.
        assert_eq!(
            owns(&all),
            [
                "--own=org.mpris.MediaPlayer2.*",
                "--own=org.gnome.Nautilus",
                "--own=org.gnome.Nautilus.*"
            ]
        );
        assert!(all.contains(&"--log".to_owned()));
        // Of the desktop's own there is one door, and one call on it: a
        // file to open. Nothing else of the desktop's, and nothing that
        // runs a command.
        let let_through = |name: &str| -> Vec<&String> {
            all.iter().filter(|word| word.contains(name)).collect()
        };
        assert_eq!(
            let_through("colibrium"),
            [
                "--see=dev.colibrium.Open",
                "--call=dev.colibrium.Open=dev.colibrium.Open.File@/dev/colibrium/Open"
            ]
        );
        assert!(let_through("systemd").is_empty());
        // The system bus has nothing let through.
        let system = all
            .iter()
            .position(|word| word.contains(SYSTEM_BUS))
            .unwrap();
        assert!(
            all[system..]
                .iter()
                .all(|word| !word.starts_with("--talk") && !word.starts_with("--own"))
        );
        // A program with a plain name holds a player's name and no other.
        let plain = words(&proxy(
            &places(),
            "galculator.desktop",
            "unix:path=/run/user/1000/bus",
            7,
        ));
        assert_eq!(owns(&plain), ["--own=org.mpris.MediaPlayer2.*"]);
    }
}
