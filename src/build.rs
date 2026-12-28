//! Builds a community package and installs it. A member of the community
//! wrote the recipe and Arch Linux checks none of it, so the recipe runs
//! where it cannot see the person's files, their session or other programs:
//! a sandbox with the system read-only and one folder to write in. It has
//! the network while it builds, since it downloads what it packages.
//!
//! The sandbox does not make the result safe. What is built is installed as
//! the administrator, so the person is told who keeps the recipe, how many
//! vouch for it and where it downloads from, and types their password to go
//! on. They are asked once, before the build. An administrator step then
//! waits for the package the build makes. It runs pacman and nothing else,
//! never the recipe, and a build that fails leaves it with nothing to install.
use crate::{
    aur::{Facts, Seeker},
    jobs::{self, Ended, FAILED, REFUSED, Tell},
    packages::{self, named},
    polkit::Expected,
    progress,
    secret::Ask,
};
use gtk::{gio, glib};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    fs,
    io::{Read, Seek, SeekFrom},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};

/// The sandbox, by its full path.
const BWRAP: &str = "/usr/bin/bwrap";

/// The folders a build has inside its own: the recipe, a home that is not
/// the person's, the packages it makes, what it downloads and where it works.
const PARTS: [&str; 5] = ["recipe", "home", "out", "sources", "work"];

/// What gives a command a part of the session of its own, and what keeps it
/// to some of the processor's cores, by their full paths.
const SYSTEMD_RUN: &str = "/usr/bin/systemd-run";
const TASKSET: &str = "/usr/bin/taskset";
const SYSTEMCTL: &str = "/usr/bin/systemctl";

/// The longest a build may take.
const LONGEST: Duration = Duration::from_secs(60 * 60);

/// The memory one job of a build is taken to need at most. A build gets as
/// many of the processor's cores as its memory has room for such jobs, so
/// that a large one fits instead of being ended.
const JOB: u64 = 2 << 30;

/// How much of the processor a build gets when the desktop wants it too.
/// Everything else has 100.
const WEIGHT: u32 = 20;

/// Counts the sandboxes started, so each has a name of its own.
static STARTED: AtomicU32 = AtomicU32::new(0);

/// What every build needs, as makepkg takes for granted.
const TOOLS: &str = "base-devel";

/// Asks a recipe, in the sandbox, whether it has a step that compiles.
const COMPILES: [&str; 3] = [
    "bash",
    "-c",
    "source /etc/makepkg.conf; source ./PKGBUILD; declare -F build >/dev/null && echo compiles",
];

/// Why a build stopped, for the app: the error's name and words for the person.
type Stop = (&'static str, String);

fn failed(why: impl Into<String>) -> Stop {
    (FAILED, why.into())
}

/// The command that runs `command` in the sandbox, with `folder` as the one
/// place it can write, seen as `/build`.
pub fn boxed(folder: &Path, network: bool, command: &[&str]) -> Vec<String> {
    let mut line: Vec<String> = vec![BWRAP.into(), "--unshare-all".into()];
    if network {
        line.push("--share-net".into());
    }
    let fixed = [
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        // The system, read-only. No home, no session, nothing of the person's.
        "--ro-bind /usr /usr",
        "--symlink usr/bin /bin",
        "--symlink usr/bin /sbin",
        "--symlink usr/lib /lib",
        "--symlink usr/lib /lib64",
        "--ro-bind /etc /etc",
        "--ro-bind /var/lib/pacman /var/lib/pacman",
        "--proc /proc",
        "--dev /dev",
        "--tmpfs /tmp",
        "--tmpfs /run",
        // Where names are looked up on a computer that keeps that under /run.
        "--ro-bind-try /run/systemd/resolve /run/systemd/resolve",
        // The sandbox has one user, so nothing can really be given to root.
        // fakeroot records who owns what and must not try it for real.
        "--setenv FAKEROOTDONTTRYCHOWN 1",
        "--setenv HOME /build/home",
        "--setenv PATH /usr/bin",
        "--setenv LANG C.UTF-8",
        "--setenv USER builder",
        "--setenv PKGDEST /build/out",
        "--setenv SRCDEST /build/sources",
        "--setenv BUILDDIR /build/work",
        "--chdir /build/recipe",
    ];
    line.extend(["--bind".into(), folder.to_string_lossy().into_owned()]);
    line.push("/build".into());
    line.extend(
        fixed
            .iter()
            .flat_map(|part| part.split(' '))
            .map(String::from),
    );
    line.push("--".into());
    line.extend(command.iter().map(|part| (*part).to_owned()));
    line
}

/// What a recipe says of itself, as `makepkg --printsrcinfo` prints it.
#[derive(Debug, Default, PartialEq)]
pub struct Recipe {
    /// Every package the recipe makes.
    pub names: Vec<String>,
    /// The kinds of computer it builds on.
    pub machines: Vec<String>,
    /// What it needs only while it is built.
    pub tools: Vec<String>,
    /// What the package needs once installed. A recipe that compiles needs
    /// these while it is built too.
    pub runs: Vec<String>,
    /// What it downloads or brings along.
    pub sources: Vec<String>,
}

/// Reads what the recipe prints about itself, for this kind of computer.
pub fn recipe(printed: &str, machine: &str) -> Recipe {
    let mut recipe = Recipe::default();
    for line in printed.lines() {
        let Some((key, value)) = line.trim().split_once(" = ") else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim().to_owned());
        // A key may end with the kind of computer it is for.
        let key = key.strip_suffix(&format!("_{machine}")).unwrap_or(key);
        match key {
            "pkgname" => recipe.names.push(value),
            "arch" => recipe.machines.push(value),
            "makedepends" => recipe.tools.push(value),
            "depends" => recipe.runs.push(value),
            "source" => recipe.sources.push(value),
            _ => {}
        }
    }
    // One package of a recipe may need another of the same recipe, which the build makes.
    let names = recipe.names.clone();
    let tidy = |needs: &mut Vec<String>| {
        needs.retain(|need| !names.iter().any(|name| name == bare(need)));
        needs.sort();
        needs.dedup();
    };
    tidy(&mut recipe.tools);
    tidy(&mut recipe.runs);
    recipe
}

/// The name in something a recipe needs, without the version it asks for.
fn bare(need: &str) -> &str {
    need.split(['<', '>', '=']).next().unwrap_or(need)
}

/// Whether something a recipe needs is a name pacman can be handed: a
/// package's name, and perhaps a version to compare with.
fn need(text: &str) -> bool {
    let rest = &text[bare(text).len()..];
    let version = rest.trim_start_matches(['<', '>', '=']);
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"@._+-:~".contains(&b);
    named(bare(text)) && rest.len() - version.len() <= 2 && version.bytes().all(plain)
}

/// The sites a recipe downloads from. A source with no address is a file
/// that comes with the recipe.
pub fn hosts(sources: &[String]) -> Vec<String> {
    let host = |source: &String| {
        let address = source
            .split_once("::")
            .map_or(source.as_str(), |(_, rest)| rest);
        let (_, rest) = address.split_once("://")?;
        let host = rest.split(['/', '?', '#']).next()?;
        let host = host.rsplit('@').next()?.split(':').next()?.to_lowercase();
        let plain = |b: u8| b.is_ascii_alphanumeric() || b".-".contains(&b);
        (!host.is_empty() && host.bytes().all(plain)).then_some(host)
    };
    let mut hosts: Vec<String> = sources.iter().filter_map(host).collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// The month and year of a moment given in seconds since 1970.
pub fn month(seconds: u64) -> String {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    // Days since 1970 to a year and month, counted from March so that the
    // leap day is the last of its year.
    let days = (seconds / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let from_march = (5 * of_year + 2) / 153;
    let month = (from_march + 2) % 12;
    let year = year_of_era + era * 400 + i64::from(month < 2);
    format!("{} {year}", NAMES[month as usize])
}

/// A number with its thousands set apart, as people write it.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn count(many: usize) -> String {
    match many {
        1 => "1 package".to_owned(),
        many => format!("{many} packages"),
    }
}

/// A few names in a sentence, and how many more there are.
fn some(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(6).map(String::as_str).collect();
    match names.len() - shown.len() {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// The one card for a community build: who stands behind it, where it comes
/// from, and everything from Arch Linux that is installed for it, to build
/// it with and to run it. The password is asked here, before the build.
pub fn card(
    facts: &Facts,
    sites: &[String],
    bring: &[String],
    others: &[String],
    download: u64,
    asker: &str,
) -> Ask {
    let mut lines = vec![
        facts.about.clone(),
        "A community build from the AUR. Arch Linux has not checked it.".to_owned(),
    ];
    let keeper = match &facts.maintainer {
        Some(keeper) => format!("Kept by {keeper}."),
        None => "Nobody keeps it now.".to_owned(),
    };
    let votes = match facts.votes {
        1 => "1 vote".to_owned(),
        votes => format!("{} votes", grouped(votes)),
    };
    let since = facts
        .added
        .map(|added| format!(" There since {}.", month(added)));
    lines.push(format!("{keeper} {votes}.{}", since.unwrap_or_default()));
    if facts.flagged {
        lines.push("It is marked as out of date.".to_owned());
    }
    lines.push(match sites.is_empty() {
        true => "Built on this computer from the files in its recipe.".to_owned(),
        false => format!(
            "Built on this computer from downloads from {}.",
            some(sites)
        ),
    });
    if !bring.is_empty() {
        lines.push(format!(
            "Installs {} it needs from Arch Linux first: {}.",
            count(bring.len()),
            some(bring)
        ));
    }
    if !others.is_empty() {
        lines.push(format!(
            "Installs {} more from Arch Linux with it: {}.",
            count(others.len()),
            some(others)
        ));
    }
    if download > 0 {
        lines.push(format!(
            "{} to download from Arch Linux.",
            packages::size(download)
        ));
    }
    lines.push(
        "It is installed when it is built, which can take minutes. Your password is not asked again."
            .to_owned(),
    );
    lines.retain(|line| !line.is_empty());
    Ask {
        title: format!("Install {}?", facts.name),
        lines,
        note: format!("{asker} asked for this."),
        act: "Install".to_owned(),
    }
}

/// What of `needs` is not on this computer, as pacman judges it.
fn unmet(needs: &[String]) -> Option<Vec<String>> {
    let mut asked = vec!["-T", "--"];
    asked.extend(needs.iter().map(String::as_str));
    let (_, printed, _) = packages::run(&asked)?;
    Some(
        printed
            .lines()
            .map(|line| line.trim().to_owned())
            .filter(|line| need(line))
            .collect(),
    )
}

/// What pacman said it cannot find or satisfy, if that is why it stopped.
fn absent(said: &str) -> Option<&str> {
    said.lines().find_map(|line| {
        let found = line.strip_prefix("error: target not found: ");
        let unsatisfied = || {
            let rest = line.split_once("unable to satisfy dependency '")?.1;
            rest.split('\'').next()
        };
        found.or_else(unsatisfied)
    })
}

/// Why pacman cannot bring something a community build needs.
fn lacking(package: &str, said: &str) -> String {
    match absent(said) {
        Some(lacking) => format!(
            "{package} needs {}, which is not in Arch Linux's lists. It may be another community \
            build, and installing one for another is not built yet.",
            bare(lacking.trim())
        ),
        None => {
            let errors = said.lines().filter_map(|line| line.strip_prefix("error: "));
            let errors: Vec<&str> = errors.collect();
            format!(
                "pacman could not work out what {package} needs. {}",
                errors.join(". ")
            )
        }
    }
}

/// Every package pacman would install for these targets, each with its
/// size. Nothing is changed.
fn planned(package: &str, told: &[&str], targets: &[String]) -> Result<Vec<(String, u64)>, String> {
    let mut asked: Vec<&str> = told.to_vec();
    asked.extend(["--print", "--print-format", "%n %s", "--"]);
    asked.extend(targets.iter().map(String::as_str));
    let unread = || "The desktop could not run pacman.".to_owned();
    let (fine, printed, said) = packages::run(&asked).ok_or_else(unread)?;
    match fine {
        true => Ok(packages::sized(&printed)),
        false => Err(lacking(package, &format!("{printed}\n{said}"))),
    }
}

/// The names in a plan and what they come to, leaving out the one package
/// that is not downloaded.
fn brought(plan: Vec<(String, u64)>, built: Option<&str>) -> (Vec<String>, u64) {
    let rest = plan
        .into_iter()
        .filter(|(name, _)| Some(name.as_str()) != built);
    let rest: Vec<(String, u64)> = rest.collect();
    let download = rest.iter().map(|(_, size)| size).sum();
    (rest.into_iter().map(|(name, _)| name).collect(), download)
}

/// The package file a build made for `package`, among all it made.
fn made(out: &Path, package: &str) -> Option<PathBuf> {
    let files = fs::read_dir(out).ok()?.flatten().map(|entry| entry.path());
    files.filter(|file| file.is_file()).find(|file| {
        let path = file.to_string_lossy();
        let named = packages::run(&["-Qp", "--", &path]).filter(|(fine, ..)| *fine);
        named.is_some_and(|(_, printed, _)| printed.split_whitespace().next() == Some(package))
    })
}

/// A folder for one build, which only the person can read.
fn folder(base: &str) -> Option<PathBuf> {
    let moment = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let name = format!("{base}-{}", moment.map_or(0, |since| since.as_millis()));
    let folder = crate::place::cache("build")?.join(name);
    fs::create_dir_all(&folder).ok()?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).ok()?;
    for part in PARTS {
        fs::create_dir(folder.join(part)).ok()?;
    }
    Some(folder)
}

/// Removes a build's folder. A build may leave files it marked read-only.
fn clear(folder: &Path) {
    if fs::remove_dir_all(folder).is_ok() {
        return;
    }
    let loosened = std::process::Command::new("chmod")
        .args(["-R", "u+rwX", "--"])
        .arg(folder)
        .status();
    if loosened.is_ok() {
        let _ = fs::remove_dir_all(folder);
    }
}

/// What a build may take of the computer. A recipe is a stranger's, and a
/// large program compiled with every core takes more memory than a computer
/// has: the desktop stops answering and the system ends whatever it picks.
/// Held to its share, only the build ends, and the person is told why.
#[derive(Debug, PartialEq)]
pub struct Share {
    /// In bytes. None of it may be moved out to the disk to make room.
    pub memory: u64,
    /// The cores it may run on. Programs that build start one job for each.
    pub cores: Vec<usize>,
}

/// Half of the `memory`, and the last of the `cores`: one for each job that
/// half has room for.
pub fn share(memory: u64, cores: &[usize]) -> Share {
    let memory = memory / 2;
    let jobs = usize::try_from(memory / JOB).unwrap_or(usize::MAX);
    let jobs = jobs.clamp(1, cores.len().max(1));
    Share {
        memory,
        cores: cores[cores.len().saturating_sub(jobs)..].to_vec(),
    }
}

/// The cores in a list as the system writes one, such as "0-3,8,10-11".
fn listed(list: &str) -> Vec<usize> {
    let span = |part: &str| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last) = (first.trim().parse().ok()?, last.trim().parse().ok()?);
        // No computer has this many. A longer span is not a list of cores.
        (first <= last && last - first < 4096).then_some(first..=last)
    };
    list.split(',').filter_map(span).flatten().collect()
}

/// This computer's memory in bytes, and the cores this program may run on.
fn computer() -> Option<(u64, Vec<usize>)> {
    let said = fs::read_to_string("/proc/meminfo").ok()?;
    let memory = said
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))?;
    let memory: u64 = memory.trim().strip_suffix("kB")?.trim().parse().ok()?;
    let said = fs::read_to_string("/proc/self/status").ok()?;
    let cores = said
        .lines()
        .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))?;
    let cores = listed(cores);
    (!cores.is_empty()).then_some((memory * 1024, cores))
}

/// The command that runs `line` in a part of the session of its own, named
/// `unit`, where it gets no more than its share.
pub fn held(unit: &str, share: &Share, line: Vec<String>) -> Vec<String> {
    let mut held: Vec<String> = [SYSTEMD_RUN, "--user", "--scope", "--quiet"]
        .map(String::from)
        .to_vec();
    held.extend([format!("--unit={unit}"), "--slice=app.slice".into()]);
    let limits = [
        format!("MemoryMax={}", share.memory),
        "MemorySwapMax=0".to_owned(),
        // When the system ends one part of it for want of memory, the rest
        // goes too: it cannot finish, and would go on taking what it was given.
        "OOMPolicy=kill".to_owned(),
        format!("CPUWeight={WEIGHT}"),
    ];
    for limit in limits {
        held.extend(["-p".to_owned(), limit]);
    }
    let cores: Vec<String> = share.cores.iter().map(usize::to_string).collect();
    held.extend(["--", TASKSET, "-c"].map(String::from));
    held.push(cores.join(","));
    held.extend(line);
    held
}

/// Whether the part of the session named `unit` was ended because it took
/// more memory than its share, as the session's manager tells it. The
/// manager hears of an end a moment after this program does, so it is asked
/// until it has. One that ended badly stays known to the manager until it
/// is let go of, which is done here.
async fn starved(unit: &str) -> bool {
    let ask = [
        SYSTEMCTL,
        "--user",
        "show",
        "-p",
        "ActiveState",
        "-p",
        "Result",
        unit,
    ];
    let ask = ask.map(OsStr::new);
    let mut starved = false;
    for _ in 0..40 {
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let Ok(asked) = gio::SubprocessLauncher::new(flags).spawn(&ask) else {
            break;
        };
        let Ok((Some(said), _)) = asked.communicate_utf8_future(None).await else {
            break;
        };
        let has = |line: &str| said.lines().any(|said| said == line);
        starved = has("Result=oom-kill");
        if starved || !(has("ActiveState=active") || has("ActiveState=deactivating")) {
            break;
        }
        glib::timeout_future(Duration::from_millis(50)).await;
    }
    let forget = [SYSTEMCTL, "--user", "reset-failed", unit].map(OsStr::new);
    let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
    if let Ok(forgetting) = gio::SubprocessLauncher::new(flags).spawn(&forget) {
        let _ = forgetting.wait_future().await;
    }
    starved
}

/// Hears each piece a log gains while the work that writes it runs.
type Heard = Rc<dyn Fn(&str)>;

/// What a file has gained since it was last read up to `read`.
fn grown(path: &Path, read: &Cell<u64>) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    file.seek(SeekFrom::Start(read.get())).ok()?;
    let mut piece = Vec::new();
    let more = file.read_to_end(&mut piece).ok()?;
    read.set(read.get() + more as u64);
    (more > 0).then(|| String::from_utf8_lossy(&piece).into_owned())
}

/// Runs a command in the sandbox and gives whether it succeeded and what it
/// printed. With `log` what it prints goes to that file, for work that
/// prints a lot, and the command is stopped if it takes too long. Every one
/// is held to a build's share of the computer: all of them run the recipe.
/// One that cannot be held is not run.
async fn sandboxed(
    folder: &Path,
    network: bool,
    command: &[&str],
    log: Option<(&Path, Heard)>,
) -> Option<(bool, String)> {
    let (memory, cores) = computer()?;
    let share = share(memory, &cores);
    shared(folder, network, command, log, memory, &share).await
}

/// The same, with the share said: `memory` is all the computer has.
async fn shared(
    folder: &Path,
    network: bool,
    command: &[&str],
    log: Option<(&Path, Heard)>,
    memory: u64,
    share: &Share,
) -> Option<(bool, String)> {
    let started = STARTED.fetch_add(1, Ordering::Relaxed);
    let unit = format!("clbr-build-{}-{started}.scope", std::process::id());
    let line = held(&unit, share, boxed(folder, network, command));
    let line: Vec<&OsStr> = line.iter().map(OsStr::new).collect();
    let Some((log, heard)) = log else {
        let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE;
        let child = gio::SubprocessLauncher::new(flags).spawn(&line).ok()?;
        let (printed, _) = child.communicate_utf8_future(None).await.ok()?;
        let printed = printed
            .map(|printed| printed.to_string())
            .unwrap_or_default();
        let well = child.is_successful();
        if !well {
            starved(&unit).await;
        }
        return Some((well, printed));
    };
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDERR_MERGE);
    launcher.set_stdout_file_path(Some(log));
    let child = launcher.spawn(&line).ok()?;
    let stopped: Rc<Cell<bool>> = Rc::default();
    let late = {
        let (child, stopped) = (child.clone(), stopped.clone());
        glib::timeout_add_local_once(LONGEST, move || {
            stopped.set(true);
            child.force_exit();
        })
    };
    // What it prints is passed on as the log grows, for whoever follows the work.
    let tail = {
        let (log, read) = (log.to_owned(), Cell::new(0));
        glib::timeout_add_local(Duration::from_millis(300), move || {
            if let Some(piece) = grown(&log, &read) {
                heard(&piece);
            }
            glib::ControlFlow::Continue
        })
    };
    let waited = child.wait_future().await;
    tail.remove();
    // A timer that has gone off is already gone.
    if !stopped.get() {
        late.remove();
    }
    waited.ok()?;
    let printed = fs::read(log).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    let (well, mut printed) = (child.is_successful(), printed.unwrap_or_default());
    if stopped.get() {
        printed.push_str(&format!(
            "\nERROR: It was not done after {} minutes, which is as long as a build may take.\n",
            LONGEST.as_secs() / 60
        ));
    }
    if !well && starved(&unit).await {
        // The last word on why, in the form the build's own complaints take.
        printed.push_str(&format!(
            "\nERROR: It needed more memory than a build may use on this computer: {} of its {}.\n",
            packages::size(share.memory),
            packages::size(memory)
        ));
    }
    Some((well, printed))
}

/// The last thing a build complained of, for the person.
fn complaint(printed: &str) -> String {
    let lines = || {
        printed
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    };
    let error = lines().rfind(|line| line.contains("ERROR:"));
    let said = error
        .or_else(|| lines().next_back())
        .unwrap_or("It gave no reason.");
    let said = said
        .trim_start_matches("==> ")
        .trim_start_matches("ERROR: ");
    said.chars().take(300).collect()
}

/// Runs something that asks pacman a question, away from the thread that draws.
async fn asked<T: Send + 'static>(ask: impl FnOnce() -> T + Send + 'static) -> Result<T, Stop> {
    let done = gio::spawn_blocking(ask).await;
    done.map_err(|_| failed("The desktop could not run pacman."))
}

/// How a command run as the administrator ended, as an error for the app.
fn ended(ended: Ended, otherwise: impl FnOnce(&str) -> String) -> Result<(), Stop> {
    match ended {
        Ended::Done => Ok(()),
        Ended::Dismissed => Err((
            REFUSED,
            "You did not allow it, so nothing was changed.".to_owned(),
        )),
        Ended::Denied => Err((
            REFUSED,
            "The system did not allow it, so nothing was changed.".to_owned(),
        )),
        Ended::Unstarted => Err(failed("The desktop could not start pacman.")),
        Ended::Failed(said) => Err(failed(otherwise(&said))),
    }
}

/// Builds one community package in `folder` and installs it.
async fn within(
    folder: &Path,
    seeker: &Seeker,
    expected: &Expected,
    tell: &Tell,
    asker: &str,
    facts: &Facts,
) -> Result<(), Stop> {
    let package = facts.name.as_str();
    let bytes = seeker.recipe(&facts.base).await.map_err(failed)?;
    fs::write(folder.join("recipe.tar.gz"), &bytes)
        .map_err(|_| failed("The desktop could not keep the recipe."))?;
    let unpack = [
        "bsdtar",
        "-xf",
        "/build/recipe.tar.gz",
        "--strip-components=1",
        "-C",
        "/build/recipe",
    ];
    let unreadable = || failed(format!("The recipe for {package} could not be read."));
    let (unpacked, _) = sandboxed(folder, false, &unpack, None)
        .await
        .ok_or_else(unreadable)?;
    // The recipe says what it is by being run, so even this is done in the sandbox.
    let describe = ["makepkg", "--printsrcinfo"];
    let described = sandboxed(folder, false, &describe, None).await;
    let (described, printed) = described.ok_or_else(unreadable)?;
    if !unpacked || !described {
        return Err(unreadable());
    }
    let recipe = recipe(&printed, std::env::consts::ARCH);
    if !recipe.names.iter().any(|name| name == package) {
        return Err(unreadable());
    }
    let fits = |machine: &String| machine == "any" || machine == std::env::consts::ARCH;
    if !recipe.machines.iter().any(fits) {
        return Err(failed(format!(
            "{package} is not made for this kind of computer."
        )));
    }
    let every = recipe.tools.iter().chain(&recipe.runs);
    if let Some(odd) = every.clone().find(|text| !need(text)) {
        let odd: String = odd.chars().take(60).collect();
        return Err(failed(format!(
            "The recipe for {package} needs “{odd}”, which the desktop cannot read as a package."
        )));
    }

    // What the build needs and this computer lacks is installed first, from
    // Arch Linux. A recipe that only packs up what it downloads needs its
    // tools then, and pacman brings the rest when the package is installed.
    // One that compiles needs it all now.
    let compiles = sandboxed(folder, false, &COMPILES, None).await;
    let compiles = compiles.is_none_or(|(_, printed)| printed.contains("compiles"));
    let unasked = || failed("The desktop could not run pacman.");
    let mut needs = recipe.tools.clone();
    let mut later = Vec::new();
    if compiles {
        needs.extend(recipe.runs.iter().cloned());
    } else {
        let runs = recipe.runs.clone();
        later = asked(move || unmet(&runs)).await?.ok_or_else(unasked)?;
    }
    needs.push(TOOLS.to_owned());
    let lacking = asked(move || unmet(&needs)).await?.ok_or_else(unasked)?;
    // Everything pacman would bring is worked out before the person is
    // asked, since they are asked once. Nothing is built for a package that
    // could not be installed after.
    let (mut bring, mut others, mut download) = (Vec::new(), Vec::new(), 0);
    if !lacking.is_empty() {
        let (name, targets) = (package.to_owned(), lacking.clone());
        let plan = asked(move || planned(&name, &["-S", "--needed"], &targets)).await?;
        (bring, download) = brought(plan.map_err(failed)?, None);
    }
    if !later.is_empty() {
        let name = package.to_owned();
        let every: Vec<String> = lacking.iter().chain(&later).cloned().collect();
        let plan = asked(move || planned(&name, &["-S", "--needed"], &every)).await?;
        let (all, total) = brought(plan.map_err(failed)?, None);
        others = all
            .into_iter()
            .filter(|name| !bring.contains(name))
            .collect();
        download = total;
    }

    // The one password. With it pacman installs what the build needs, and
    // an administrator step waits for the package the build makes.
    let card = card(
        facts,
        &hosts(&recipe.sources),
        &bring,
        &others,
        download,
        asker,
    );
    let mut pacman = progress::Pacman::new(progress::NEEDS, bring.len());
    // Fetching and installing the tools is one step to whoever follows.
    let mut heard = |line: &str| {
        let (_, share) = pacman.hear(line);
        tell.say((progress::NEEDS, share));
    };
    tell.say((progress::ASKING, None));
    let held = match jobs::hold(expected, card, &bring, &mut heard).await {
        Ok(held) => held,
        Err(why) => {
            let unmet = ended(why, |said| {
                format!(
                    "What {package} needs was not installed. {}",
                    packages::trouble(package, said)
                )
            });
            return unmet.and(Err(unasked()));
        }
    };

    let log = folder.join("build.log");
    let build = [
        "makepkg",
        "--nodeps",
        "--nocheck",
        "--skippgpcheck",
        "--noconfirm",
        "--noprogressbar",
        "--nocolor",
    ];
    let unbuilt = |why: &str| failed(format!("{package} could not be built. {why}"));
    let follow: Heard = {
        let (tell, makepkg) = (tell.clone(), RefCell::new(progress::Makepkg::default()));
        Rc::new(move |piece| tell.say(makepkg.borrow_mut().hear(piece)))
    };
    tell.say((progress::DOWNLOADING, None));
    let built = sandboxed(folder, true, &build, Some((&log, follow))).await;
    let (built, printed) = built.ok_or_else(|| unbuilt("The sandbox could not be started."))?;
    if !built {
        return Err(unbuilt(&complaint(&printed)));
    }
    let (out, name) = (folder.join("out"), package.to_owned());
    let file = asked(move || made(&out, &name)).await?;
    let file = file.map(|file| file.to_string_lossy().into_owned());
    // The waiting step is handed the file's name on a line of its own.
    let file = file.filter(|file| !file.contains('\n'));
    let file = file.ok_or_else(|| unbuilt("It made no package of that name."))?;

    // The person agreed to what the recipe said it needs. A package that
    // turns out to need more is not installed on that word.
    let (name, target) = (package.to_owned(), vec![file.clone()]);
    let plan = asked(move || planned(&name, &["-U"], &target)).await?;
    let (after, _) = brought(plan.map_err(failed)?, Some(package));
    let said = |name: &String| others.contains(name) || bring.contains(name);
    let unsaid: Vec<String> = after.into_iter().filter(|name| !said(name)).collect();
    if !unsaid.is_empty() {
        return Err(failed(format!(
            "{package} was built, but it needs {} from Arch Linux that its recipe did not name: {}. It was not installed.",
            count(unsaid.len()),
            some(&unsaid)
        )));
    }
    let mut pacman = progress::Pacman::new(progress::INSTALLING, others.len() + 1);
    let mut heard = |line: &str| tell.say(pacman.hear(line));
    tell.say((progress::INSTALLING, None));
    ended(held.install(&file, &mut heard).await, |said| {
        packages::failure(packages::Work::Install, package, said)
    })
}

/// Builds a community package and installs it, from start to finish.
pub async fn build(
    seeker: &Seeker,
    expected: &Expected,
    tell: &Tell,
    asker: &str,
    package: &str,
) -> Result<(), Stop> {
    if !named(package) {
        return Err(failed("That is not the name of a package."));
    }
    let name = package.to_owned();
    if asked(move || packages::details_listed(&name)).await? {
        return Err(failed(format!(
            "{package} is in Arch Linux's own lists. Install it from there."
        )));
    }
    let facts = seeker.facts(package).await.map_err(failed)?;
    let folder = folder(&facts.base)
        .ok_or_else(|| failed("The desktop could not make a folder to build in."))?;
    let done = within(&folder, seeker, expected, tell, asker, &facts).await;
    clear(&folder);
    done
}

/// Clears the folders of builds that an agent which stopped left behind.
pub fn clear_all() {
    let builds = crate::place::cache("build");
    for entry in builds
        .into_iter()
        .flat_map(fs::read_dir)
        .flatten()
        .flatten()
    {
        clear(&entry.path());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRINTED: &str = "pkgbase = google-chrome
\tpkgdesc = The popular web browser by Google (Stable Channel)
\tpkgver = 159.0.8154.112
\tarch = x86_64
\tarch = aarch64
\tmakedepends = gendesk
\tdepends = alsa-lib
\tdepends = gtk3>=3.24
\tdepends = google-chrome-common=159
\tdepends_aarch64 = only-on-arm
\tsource = eula_text.html
\tsource = launcher::git+https://user@github.com:443/some/thing.git#tag=1
\tsource_x86_64 = https://dl.google.com/linux/chrome/deb/pool/main/g/chrome_amd64.deb
\tsource_aarch64 = https://arm.example.org/chrome_arm64.deb

pkgname = google-chrome

pkgname = google-chrome-common
\tdepends = bash
";

    #[test]
    fn reads_what_a_recipe_makes_needs_and_downloads() {
        let recipe = recipe(PRINTED, "x86_64");
        assert_eq!(recipe.names, ["google-chrome", "google-chrome-common"]);
        assert_eq!(recipe.machines, ["x86_64", "aarch64"]);
        // Its own other package and what is only for another computer are left out.
        assert_eq!(recipe.tools, ["gendesk"]);
        assert_eq!(recipe.runs, ["alsa-lib", "bash", "gtk3>=3.24"]);
        assert_eq!(hosts(&recipe.sources), ["dl.google.com", "github.com"]);
        assert!(hosts(&["eula_text.html".to_owned()]).is_empty());
    }

    #[test]
    fn takes_only_a_package_and_a_version_as_a_need() {
        for fine in [
            "gtk3",
            "gtk3>=3.24",
            "glibc=2.40-1",
            "qt6-base>1:6.7",
            "libc++",
        ] {
            assert!(need(fine), "{fine}");
        }
        for odd in [
            "",
            "--root=/x",
            "a b",
            "a;b",
            "gtk3>=>3",
            "a>=$(x)",
            "../x",
            "-S",
        ] {
            assert!(!need(odd), "{odd}");
        }
    }

    #[test]
    fn the_sandbox_shares_one_folder_and_the_network_only_when_told() {
        let line = boxed(
            Path::new("/cache/build/x"),
            false,
            &["makepkg", "--printsrcinfo"],
        );
        let said = line.join(" ");
        assert!(said.starts_with("/usr/bin/bwrap --unshare-all --bind /cache/build/x /build "));
        assert!(said.ends_with(" -- makepkg --printsrcinfo"));
        assert!(!said.contains("--share-net"));
        assert!(said.contains("--clearenv") && said.contains("--ro-bind /usr /usr"));
        // Nothing of the person's is handed in.
        assert!(!said.contains(" /home") && !said.contains("/run/user"));
        let open = boxed(Path::new("/cache/build/x"), true, &["makepkg"]);
        assert_eq!(open[2], "--share-net");
    }

    #[test]
    fn a_build_gets_half_the_memory_and_a_core_for_each_job_that_fits() {
        let cores: Vec<usize> = (0..12).collect();
        // The test computer: 13.4 GB and twelve cores.
        let share = share(14_076_532 * 1024, &cores);
        assert_eq!(share.memory, 7_207_184_384);
        assert_eq!(share.cores, [9, 10, 11]);
        // A small computer still builds, one job at a time.
        assert_eq!(super::share(2 << 30, &cores).cores, [11]);
        // A large one gives no more cores than it has, and none twice.
        assert_eq!(super::share(256 << 30, &cores).cores, cores);
        assert_eq!(super::share(256 << 30, &[]).cores, [] as [usize; 0]);
        assert_eq!(listed(" 0-3,8,10-11\n"), [0, 1, 2, 3, 8, 10, 11]);
        assert_eq!(listed("5"), [5]);
        // Nothing that is not a list of cores is taken for one.
        assert_eq!(listed("3-1,x,0-99999999"), [] as [usize; 0]);
    }

    /// Starts real sandboxes, so it wants bwrap and a session with its
    /// manager, and is run by hand: `cargo test --features web -- --ignored`.
    #[test]
    #[ignore = "starts real sandboxes"]
    fn a_build_that_takes_too_much_memory_is_ended_alone_and_says_so() {
        let folder = std::env::temp_dir().join(format!("clbr-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        for part in PARTS {
            fs::create_dir_all(folder.join(part)).unwrap();
        }
        let (memory, cores) = computer().unwrap();
        let share = Share {
            memory: 256 << 20,
            cores: cores[..1].to_vec(),
        };
        let log = folder.join("build.log");
        let run = |command: &[&str]| {
            let heard: Heard = Rc::new(|_| {});
            let (began, log) = (std::time::Instant::now(), Some((log.as_path(), heard)));
            let ran = shared(&folder, false, command, log, memory, &share);
            let ran = glib::MainContext::default().block_on(ran);
            (ran.unwrap(), began.elapsed())
        };
        // Programs that build count the cores they were given.
        let ((well, printed), _) = run(&["nproc"]);
        assert!(well && printed.trim() == "1", "{printed}");
        // One part takes a gigabyte. The rest would go on for a minute.
        let greedy = "echo began; python3 -c 'x = bytearray(b\"x\") * (1 << 30)'; sleep 60";
        let ((well, printed), took) = run(&["sh", "-c", greedy]);
        assert!(!well && printed.contains("began"), "{printed}");
        let why =
            "ERROR: It needed more memory than a build may use on this computer: 256.0 MB of its ";
        assert!(printed.contains(why), "{printed}");
        assert!(
            complaint(&printed).starts_with("It needed more memory"),
            "{printed}"
        );
        assert!(took < Duration::from_secs(10), "{took:?}");
        // The same within its share is left to finish.
        let ((well, printed), _) = run(&[
            "sh",
            "-c",
            "python3 -c 'x = bytearray(b\"x\") * (64 << 20)'; echo fits",
        ]);
        assert!(
            well && printed.contains("fits") && !printed.contains("ERROR"),
            "{printed}"
        );
        // Nothing of it is left with the session's manager.
        let left = std::process::Command::new(SYSTEMCTL)
            .args([
                "--user",
                "list-units",
                "--all",
                "--no-legend",
                "clbr-build-*",
            ])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&left.stdout).trim(), "");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_build_is_held_to_its_share_in_a_part_of_the_session_of_its_own() {
        let share = Share {
            memory: 4096,
            cores: vec![9, 10, 11],
        };
        let line = vec!["/usr/bin/bwrap".to_owned(), "--unshare-all".to_owned()];
        let said = held("clbr-build-7-0.scope", &share, line).join(" ");
        assert_eq!(
            said,
            "/usr/bin/systemd-run --user --scope --quiet --unit=clbr-build-7-0.scope \
             --slice=app.slice -p MemoryMax=4096 -p MemorySwapMax=0 -p OOMPolicy=kill \
             -p CPUWeight=20 -- /usr/bin/taskset -c 9,10,11 /usr/bin/bwrap --unshare-all"
        );
    }

    #[test]
    fn names_the_month_a_package_was_added() {
        assert_eq!(month(0), "January 1970");
        assert_eq!(month(1_274_819_156), "May 2010");
        assert_eq!(month(1_709_164_800), "February 2024");
        assert_eq!(month(1_797_545_739), "December 2026");
    }

    fn facts() -> Facts {
        Facts {
            name: "google-chrome".to_owned(),
            base: "google-chrome".to_owned(),
            about: "The popular web browser by Google (Stable Channel)".to_owned(),
            maintainer: Some("gromit".to_owned()),
            votes: 2377,
            added: Some(1_274_819_156),
            flagged: false,
        }
    }

    #[test]
    fn the_card_says_who_stands_behind_a_build_and_all_it_brings() {
        let sites = ["dl.google.com".to_owned()];
        let bring = ["fakeroot".to_owned(), "gcc".to_owned()];
        let others = ["libxss".to_owned()];
        let said = card(&facts(), &sites, &bring, &others, 52_428_800, "Software");
        assert_eq!(said.title, "Install google-chrome?");
        let lines = [
            "The popular web browser by Google (Stable Channel)",
            "A community build from the AUR. Arch Linux has not checked it.",
            "Kept by gromit. 2,377 votes. There since May 2010.",
            "Built on this computer from downloads from dl.google.com.",
            "Installs 2 packages it needs from Arch Linux first: fakeroot, gcc.",
            "Installs 1 package more from Arch Linux with it: libxss.",
            "50.0 MB to download from Arch Linux.",
            "It is installed when it is built, which can take minutes. Your password is not asked again.",
        ];
        assert_eq!(said.lines, lines);
        assert_eq!(said.note, "Software asked for this.");
        let orphan = Facts {
            maintainer: None,
            votes: 1,
            added: None,
            flagged: true,
            ..facts()
        };
        // With nothing to bring, the card says nothing of Arch Linux's packages.
        let said = card(&orphan, &[], &[], &[], 0, "Software");
        assert_eq!(said.lines[2], "Nobody keeps it now. 1 vote.");
        assert_eq!(said.lines[3], "It is marked as out of date.");
        assert_eq!(
            said.lines[4],
            "Built on this computer from the files in its recipe."
        );
        assert_eq!(said.lines.len(), 6);
    }

    #[test]
    fn says_what_a_build_needs_that_arch_linux_lacks() {
        let said = "error: target not found: electron-bin>=30\n";
        let why = lacking("some-app", said);
        assert!(
            why.starts_with("some-app needs electron-bin, which is not in Arch Linux's lists.")
        );
        let said = "error: failed to prepare transaction (could not satisfy dependencies)\n:: unable to satisfy dependency 'libfoo' required by some-app\n";
        assert!(lacking("some-app", said).starts_with("some-app needs libfoo, which"));
    }

    #[test]
    fn says_the_last_thing_a_build_complained_of() {
        let printed = "==> Making package: x 1-1\n==> ERROR: One or more files did not pass the validity check!\n\n";
        assert_eq!(
            complaint(printed),
            "One or more files did not pass the validity check!"
        );
        assert_eq!(
            complaint("curl: (6) Could not resolve host\n"),
            "curl: (6) Could not resolve host"
        );
        assert_eq!(complaint(""), "It gave no reason.");
    }
    #[test]
    fn what_was_built_is_not_counted_as_a_download() {
        let plan = || {
            vec![
                ("lsof".to_owned(), 300),
                ("code".to_owned(), 9000),
                ("libnotify".to_owned(), 200),
            ]
        };
        let (names, download) = brought(plan(), Some("code"));
        assert_eq!(names, ["lsof", "libnotify"]);
        assert_eq!(download, 500);
        assert_eq!(brought(plan(), None).1, 9500);
    }
}
