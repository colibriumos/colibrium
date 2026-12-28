//! The programs the desktop started that are still running, and which of
//! them show no window. Many programs stay when their window is closed, to
//! fetch things or to tell the person of a message. The desktop started
//! each in a service of its own, so the kernel's list of those services is
//! the list of what runs, with no word needed from the program.
use crate::{
    hyprland,
    programs::{self, Program},
    wrap,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

/// How long a program has to be without a window before it counts as
/// running in the background. One that is starting has none for a moment,
/// and so has one that is closing.
pub const SETTLED: Duration = Duration::from_secs(5);

/// One start of a program that is still running.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// The service it runs in.
    pub unit: String,
    /// The memory all of its processes hold, in bytes.
    pub memory: u64,
}

/// The folder in which the kernel keeps this person's services.
pub fn slice() -> PathBuf {
    // SAFETY: getuid cannot fail and touches no memory.
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!(
        "/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/app.slice"
    ))
}

/// When a start was made, in milliseconds since 1970, from its name.
pub fn moment(unit: &str) -> Option<u128> {
    let made = unit.strip_suffix(".service")?.rsplit('-').next()?;
    (!made.is_empty() && made.bytes().all(|b| b.is_ascii_digit()))
        .then(|| made.parse().ok())
        .flatten()
}

/// Whether a name is that of a service the desktop starts a program in, as
/// `programs::unit` writes it. Nothing else is ever stopped by name.
pub fn valid(unit: &str) -> bool {
    let name = unit
        .strip_prefix("clbr-program-")
        .and_then(|rest| rest.strip_suffix(".service"));
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    name.is_some_and(|name| name.len() <= 200 && name.bytes().all(plain) && name.contains('-'))
        && moment(unit).is_some()
}

/// Every start that still has a process, from the kernel's folder of
/// services, in the order they were made.
pub fn starts(slice: &Path) -> Vec<Start> {
    let Ok(entries) = fs::read_dir(slice) else {
        return Vec::new();
    };
    let mut starts: Vec<Start> = entries
        .flatten()
        .filter_map(|entry| {
            let unit = entry.file_name().into_string().ok()?;
            let folder = entry.path();
            let alive = fs::read_to_string(folder.join("cgroup.procs")).ok()?;
            let memory = fs::read_to_string(folder.join("memory.current")).ok();
            let memory = memory.and_then(|bytes| bytes.trim().parse().ok());
            (valid(&unit) && !alive.trim().is_empty()).then(|| Start {
                unit,
                memory: memory.unwrap_or(0),
            })
        })
        .collect();
    starts.sort_by_key(|start| (moment(&start.unit), start.unit.clone()));
    starts
}

/// The program a start is of, among those installed.
pub fn program<'a>(unit: &str, known: &'a [Program]) -> Option<&'a Program> {
    let (head, _) = unit.strip_suffix(".service")?.rsplit_once('-')?;
    known
        .iter()
        .find(|program| programs::unit(&program.id, 0).strip_suffix("-0") == Some(head))
}

/// The starts that show a window now. Hyprland names the process behind
/// each window and the kernel says which start that process is in. Nothing
/// if Hyprland cannot be asked.
pub fn showing() -> Option<HashSet<String>> {
    let start = |pid: u32| {
        let group = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
        wrap::group(&group).map(str::to_owned)
    };
    Some(hyprland::windows()?.into_iter().filter_map(start).collect())
}

/// Since when each start has been without a window.
#[derive(Default)]
pub struct Quiet {
    since: HashMap<String, u128>,
    looked: bool,
}

impl Quiet {
    /// Takes the starts that run and the ones that show a window at `now`,
    /// in milliseconds since 1970. Gives the starts that have been without
    /// a window for `SETTLED`, and how long until the next one will have.
    pub fn look(
        &mut self,
        starts: &[Start],
        showing: &HashSet<String>,
        now: u128,
    ) -> (HashSet<String>, Option<Duration>) {
        // Whoever looks for the first time cannot know how long a start has
        // been without a window, so it is taken to be since it was made.
        let first = !std::mem::replace(&mut self.looked, true);
        let hidden = |unit: &str| !showing.contains(unit);
        self.since
            .retain(|unit, _| hidden(unit) && starts.iter().any(|start| &start.unit == unit));
        for start in starts.iter().filter(|start| hidden(&start.unit)) {
            let made = moment(&start.unit).filter(|_| first).unwrap_or(now);
            self.since
                .entry(start.unit.clone())
                .or_insert(made.min(now));
        }
        let due = SETTLED.as_millis();
        let waited = |since: &u128| now.saturating_sub(*since);
        let quiet = self.since.iter().filter(|(_, since)| waited(since) >= due);
        let quiet = quiet.map(|(unit, _)| unit.clone()).collect();
        let left = self
            .since
            .values()
            .map(waited)
            .filter(|waited| *waited < due);
        let next = left.map(|waited| due - waited).min();
        (quiet, next.map(|left| Duration::from_millis(left as u64)))
    }
}

/// What a page is told: [{ start, program, name, background, memory }].
/// `background` is true for a start that has been without a window for a
/// while. A start whose program is no longer installed has no `program`.
pub fn list(starts: &[Start], quiet: &HashSet<String>, known: &[Program]) -> Value {
    let told = |start: &Start| {
        let program = program(&start.unit, known);
        let spare = || {
            let name = start.unit.trim_start_matches("clbr-program-");
            name.rsplit_once('-')
                .map_or(name, |(name, _)| name)
                .to_owned()
        };
        json!({
            "start": start.unit,
            "program": program.map(|program| program.id.clone()),
            "name": program.map_or_else(spare, |program| program.name.clone()),
            "background": quiet.contains(&start.unit),
            "memory": start.memory,
        })
    };
    starts.iter().map(told).collect()
}

/// Asks the service manager to end a start: every process of it is asked to
/// close, and stopped if it has not after the manager's usual wait. It does
/// not wait for that.
pub fn quit(unit: &str) -> io::Result<()> {
    if !valid(unit) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let stopped = Command::new("systemctl")
        .args(["--user", "stop", "--no-block", "--", unit])
        .status()?;
    match stopped.success() {
        true => Ok(()),
        false => Err(io::Error::other("the service manager refused")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    const STEAM: &str = "clbr-program-steam-1798429293938.service";
    const SLACK: &str = "clbr-program-slack-1798430012213.service";

    fn start(unit: &str) -> Start {
        Start {
            unit: unit.to_owned(),
            memory: 0,
        }
    }

    fn known(id: &str, name: &str) -> Program {
        Program {
            id: id.to_owned(),
            name: name.to_owned(),
            about: String::new(),
            command: Vec::new(),
            icon: String::new(),
            file: PathBuf::new(),
        }
    }

    #[test]
    fn only_a_programs_own_service_is_a_start() {
        assert!(valid(STEAM));
        assert!(valid("clbr-program-org-gnome-nautilus-17.service"));
        for other in [
            "clbr-host.service",
            "clbr-app-bar-129202.service",
            "clbr-program-steam.service",
            "clbr-program-steam-12x.service",
            "clbr-program--.service",
            "clbr-program-steam-1798429293938",
            "clbr-program-Steam-1798429293938.service",
            "clbr-program-steam-1.service clbr-host.service",
            "clbr-program-../x-1.service",
            "",
        ] {
            assert!(!valid(other), "{other}");
        }
        assert_eq!(moment(STEAM), Some(1_798_429_293_938));
    }

    #[test]
    fn finds_the_program_a_start_is_of() {
        let all = [
            known("steam.desktop", "Steam"),
            known("org.gnome.Nautilus.desktop", "Files"),
        ];
        assert_eq!(program(STEAM, &all).map(|p| p.name.as_str()), Some("Steam"));
        let files = programs::unit("org.gnome.Nautilus.desktop", 42) + ".service";
        assert_eq!(
            program(&files, &all).map(|p| p.name.as_str()),
            Some("Files")
        );
        // One whose name only begins the same is another program.
        assert!(program("clbr-program-steam-runtime-5.service", &all).is_none());
        assert!(program(SLACK, &all).is_none());
    }

    #[test]
    fn a_start_is_in_the_background_once_it_has_no_window_for_a_while() {
        let (running, mut quiet) = ([start(STEAM), start(SLACK)], Quiet::default());
        let now = 1_798_430_100_000;
        // The first look: both were made long ago. Slack shows a window.
        let showing: HashSet<String> = [SLACK.to_owned()].into();
        let (hidden, next) = quiet.look(&running, &showing, now);
        assert_eq!(hidden, [STEAM.to_owned()].into());
        assert_eq!(next, None);
        // Slack's window closes. It is not in the background at once.
        let none = HashSet::new();
        let (hidden, next) = quiet.look(&running, &none, now + 1000);
        assert_eq!(hidden, [STEAM.to_owned()].into());
        assert_eq!(next, Some(SETTLED));
        let (hidden, next) = quiet.look(&running, &none, now + 3000);
        assert!(!hidden.contains(SLACK));
        assert_eq!(next, Some(Duration::from_secs(3)));
        // After the wait it is.
        let (hidden, next) = quiet.look(&running, &none, now + 6000);
        assert_eq!(hidden.len(), 2);
        assert_eq!(next, None);
        // Its window comes back, and it is not. Then it ends.
        let (hidden, _) = quiet.look(&running, &showing, now + 7000);
        assert_eq!(hidden, [STEAM.to_owned()].into());
        let (hidden, next) = quiet.look(&running[..1], &none, now + 8000);
        assert_eq!((hidden.len(), next), (1, None));
    }

    #[test]
    fn a_program_that_has_just_started_is_not_in_the_background() {
        let mut quiet = Quiet::default();
        let now = 1_798_430_100_000;
        quiet.look(&[], &HashSet::new(), now);
        // Made a minute ago by its name, but first seen now.
        let late = [start("clbr-program-slow-1798430040000.service")];
        let (hidden, next) = quiet.look(&late, &HashSet::new(), now + 10);
        assert!(hidden.is_empty());
        assert_eq!(next, Some(SETTLED));
    }

    #[test]
    fn lists_what_runs_from_the_kernels_folder() {
        let slice = env::temp_dir().join(format!("clbr-running-{}", std::process::id()));
        let make = |unit: &str, procs: &str, memory: &str| {
            fs::create_dir_all(slice.join(unit)).unwrap();
            fs::write(slice.join(unit).join("cgroup.procs"), procs).unwrap();
            fs::write(slice.join(unit).join("memory.current"), memory).unwrap();
        };
        make(SLACK, "200\n201\n", "549453824\n");
        make(STEAM, "100\n", "3275751424\n");
        // Ended, though its folder is still there: no process is in it.
        make("clbr-program-vlc-1798430000000.service", "", "0\n");
        make("clbr-app-bar-129202.service", "50\n", "1\n");
        let found = starts(&slice);
        assert_eq!(
            found,
            [
                Start {
                    unit: STEAM.to_owned(),
                    memory: 3_275_751_424
                },
                Start {
                    unit: SLACK.to_owned(),
                    memory: 549_453_824
                },
            ]
        );
        let all = [known("steam.desktop", "Steam")];
        let told = list(&found, &[STEAM.to_owned()].into(), &all);
        assert_eq!(
            told,
            json!([
                { "start": STEAM, "program": "steam.desktop", "name": "Steam",
                  "background": true, "memory": 3_275_751_424u64 },
                { "start": SLACK, "program": null, "name": "slack",
                  "background": false, "memory": 549_453_824u64 },
            ])
        );
        assert!(starts(&slice.join("missing")).is_empty());
        fs::remove_dir_all(slice).unwrap();
    }

    #[test]
    fn nothing_but_a_start_is_asked_to_end() {
        for other in ["clbr-host.service", "dbus.service", "--help", ""] {
            assert_eq!(quit(other).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        }
    }
}
