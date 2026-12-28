//! Installs and removes packages for the desktop's apps. An app's host
//! asks on the session bus, and the agent works out what would change,
//! says so on the password card and runs pacman through `pkexec`. Without
//! the person's password nothing happens. One change runs at a time, and
//! the hosts that follow it are told each step it reaches.
use crate::{
    access, app, aur, build,
    packages::{self, Plan, Work},
    polkit::Expected,
    progress,
    secret::Ask,
};
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    ffi::OsStr,
    path::PathBuf,
    rc::Rc,
};

pub const NAME: &str = "dev.colibrium.packages";
pub const PATH: &str = "/dev/colibrium/packages";
pub const CALLS: &str = "dev.colibrium.Packages";
const INTERFACE: &str = r#"<node><interface name="dev.colibrium.Packages">
  <method name="Install"><arg type="s" direction="in"/></method>
  <method name="Remove"><arg type="s" direction="in"/></method>
  <method name="Build"><arg type="s" direction="in"/></method>
  <method name="Community"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
  <method name="Follow"><arg type="s" direction="out"/></method>
  <signal name="Progress"><arg type="s"/></signal>
</interface></node>"#;

/// The person did not allow it, or whoever asked may not ask.
pub const REFUSED: &str = "dev.colibrium.Packages.Error.Refused";
/// Another change is still running.
pub const BUSY: &str = "dev.colibrium.Packages.Error.Busy";
/// pacman would not or could not do it.
pub const FAILED: &str = "dev.colibrium.Packages.Error.Failed";

/// How many hosts are told about a change. A name that has gone is never
/// used again, so an old one only takes a place until newer ones push it out.
const FOLLOWERS: usize = 16;

/// Where the change now running is, and the hosts that follow it. Only they
/// are told: what a person installs is not for every program to hear.
#[derive(Clone, Default)]
pub struct Tell(Rc<Told>);

#[derive(Default)]
struct Told {
    bus: RefCell<Option<gio::DBusConnection>>,
    /// { package, work, step, share, since }, or null while nothing is changing.
    now: RefCell<Value>,
    followers: RefCell<Vec<String>>,
}

/// Now, in thousandths of a second since 1970, as a page counts time.
fn moment() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

impl Tell {
    fn send(&self) {
        let bus = self.0.bus.borrow();
        let Some(bus) = bus.as_ref() else { return };
        let text = (self.0.now.borrow().to_string(),).to_variant();
        for follower in self.0.followers.borrow().iter() {
            let _ = bus.emit_signal(Some(follower), PATH, CALLS, "Progress", Some(&text));
        }
    }

    /// A change to `package` begins.
    fn begin(&self, work: &str, package: &str) {
        let now = json!({
            "package": package, "work": work, "step": progress::PREPARING, "share": null,
            "since": moment(),
        });
        self.0.now.replace(now);
        self.send();
    }

    /// The change has come to a step, with a share of it done when that can
    /// be told. Followers hear only of what differs from the last time.
    pub fn say(&self, (step, share): progress::Told) {
        let share = share.map(|share| (share.clamp(0.0, 1.0) * 100.0).round() / 100.0);
        let share = json!(share);
        {
            let mut now = self.0.now.borrow_mut();
            if now.is_null() || (now["step"] == step && now["share"] == share) {
                return;
            }
            // A step that says no more for a long time still shows how long it has run.
            if now["step"] != step {
                now["since"] = json!(moment());
            }
            now["step"] = json!(step);
            now["share"] = share;
        }
        self.send();
    }

    /// The change is over, however it ended.
    fn end(&self) {
        self.0.now.replace(Value::Null);
        self.send();
    }

    /// Tells `sender` from now on, and gives where the change is now.
    fn follow(&self, sender: &str) -> String {
        let mut followers = self.0.followers.borrow_mut();
        followers.retain(|follower| follower != sender);
        followers.push(sender.to_owned());
        let extra = followers.len().saturating_sub(FOLLOWERS);
        followers.drain(..extra);
        self.0.now.borrow().to_string()
    }
}

/// pacman by its full path, so nothing else of that name can stand in for it.
pub const PACMAN: &str = "/usr/bin/pacman";

/// The app whose host a process is, from the name of the service it runs in.
fn app_of(cgroup: &str) -> Option<&str> {
    let unit = cgroup.lines().find_map(|line| line.rsplit('/').next())?;
    let rest = unit.strip_prefix("clbr-app-")?.strip_suffix(".service")?;
    // The name is followed by the number of the process that started it.
    let (name, number) = rest.rsplit_once('-')?;
    let numbered = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    Some(name).filter(|name| numbered && app::valid(name))
}

/// A few names in a sentence, and how many more there are.
fn some(names: &[&String]) -> String {
    let shown: Vec<&str> = names.iter().take(6).map(|name| name.as_str()).collect();
    match names.len() - shown.len() {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// What the password card says about a change.
fn ask(work: Work, plan: &Plan, asker: &str) -> Ask {
    let others: Vec<&String> = plan
        .all
        .iter()
        .filter(|name| **name != plan.package)
        .collect();
    let count = match others.len() {
        1 => "1 package".to_owned(),
        many => format!("{many} packages"),
    };
    let mut lines = vec![plan.about.clone()];
    match work {
        Work::Install => {
            let from = plan.repo.as_deref().unwrap_or("its own lists");
            lines.push(format!(
                "From Arch Linux, {from}. {} to download.",
                packages::size(plan.download)
            ));
            if !others.is_empty() {
                lines.push(format!(
                    "Also installs {count} it needs: {}.",
                    some(&others)
                ));
            }
        }
        Work::Remove => {
            if !others.is_empty() {
                lines.push(format!(
                    "Also removes {count} nothing else needs: {}.",
                    some(&others)
                ));
            }
        }
    }
    lines.retain(|line| !line.is_empty());
    let (verb, act) = match work {
        Work::Install => ("Install", "Install"),
        Work::Remove => ("Remove", "Remove"),
    };
    Ask {
        title: format!("{verb} {}?", plan.package),
        lines,
        note: format!("{asker} asked for this."),
        act: act.to_owned(),
    }
}

/// The name of the app whose host sent a request, if it is one of the
/// desktop's and the person lets it change software. The agent checks this
/// itself and does not take the host's word for it.
async fn asker(
    bus: &gio::DBusConnection,
    sender: &str,
    apps: &std::path::Path,
    kind: &str,
) -> Option<String> {
    let reply = bus.call_future(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        Some(&(sender,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
    );
    let pid = reply.await.ok()?.child_value(0).get::<u32>()?;
    let cgroup = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let id = app_of(&cgroup)?;
    let root = apps.join(id);
    let manifest = root.is_dir().then(|| access::manifest(&root))?;
    let store = access::Store::user()?;
    let allowed = access::verdict(&store, id, &manifest, kind) == access::Verdict::Run;
    allowed.then_some(manifest.name)
}

/// Does one change from start to finish. The error names why not, for the app.
async fn change(
    bus: &gio::DBusConnection,
    sender: Option<&str>,
    apps: &std::path::Path,
    expected: &Expected,
    tell: &Tell,
    work: Work,
    package: String,
) -> Result<(), (&'static str, String)> {
    let stranger = || {
        let why = "Only an app you let install and remove software can ask for this, from its own window.";
        (REFUSED, why.to_owned())
    };
    let asker = asker(bus, sender.ok_or_else(stranger)?, apps, access::CHANGE)
        .await
        .ok_or_else(stranger)?;
    let planned = {
        let package = package.clone();
        gio::spawn_blocking(move || packages::plan(work, &package)).await
    };
    let plan = match planned {
        Ok(Ok(plan)) => plan,
        Ok(Err(why)) => return Err((FAILED, why)),
        Err(_) => {
            return Err((
                FAILED,
                "The desktop could not work out what would change.".to_owned(),
            ));
        }
    };
    let mut command = vec![PACMAN.to_owned()];
    command.extend(work.arguments(&package));
    let doing = match work {
        Work::Install => progress::INSTALLING,
        Work::Remove => progress::REMOVING,
    };
    let mut pacman = progress::Pacman::new(doing, plan.all.len());
    let mut heard = |line: &str| tell.say(pacman.hear(line));
    tell.say((progress::ASKING, None));
    match elevated(expected, ask(work, &plan, &asker), &command, &mut heard).await {
        Ended::Done => Ok(()),
        Ended::Dismissed => Err((
            REFUSED,
            "You did not allow it, so nothing was changed.".to_owned(),
        )),
        Ended::Denied => Err((
            REFUSED,
            "The system did not allow it, so nothing was changed.".to_owned(),
        )),
        Ended::Unstarted => Err((FAILED, "The desktop could not start pacman.".to_owned())),
        Ended::Failed(said) => Err((FAILED, packages::failure(work, &package, &said))),
    }
}

/// Builds and installs a community package for an app the person lets both
/// change software and search the community's packages.
async fn community(
    bus: &gio::DBusConnection,
    sender: Option<&str>,
    apps: &std::path::Path,
    expected: &Expected,
    tell: &Tell,
    seeker: &aur::Seeker,
    package: String,
) -> Result<(), (&'static str, String)> {
    let stranger = || {
        let why = "Only an app you let install software and search the community's packages can ask for this, from its own window.";
        (REFUSED, why.to_owned())
    };
    let sender = sender.ok_or_else(stranger)?;
    let asker = asker(bus, sender, apps, access::CHANGE).await;
    let asker = asker.ok_or_else(stranger)?;
    let searches = self::asker(bus, sender, apps, access::COMMUNITY).await;
    searches.ok_or_else(stranger)?;
    build::build(seeker, expected, tell, &asker, &package).await
}

/// How a command run as the administrator ended.
pub enum Ended {
    Done,
    /// The person closed the card.
    Dismissed,
    /// The system said no.
    Denied,
    /// It ran and failed, and this is what it printed.
    Failed(String),
    Unstarted,
}

/// Passes on what a command prints, a line at a time as it comes, until
/// it ends or prints `until`. True when it printed that.
async fn listened(
    lines: &gio::DataInputStream,
    said: &mut String,
    heard: &mut dyn FnMut(&str),
    until: Option<&str>,
) -> bool {
    while let Ok(Some(line)) = lines.read_line_future(glib::Priority::DEFAULT).await {
        let line = String::from_utf8_lossy(&line);
        if until == Some(line.as_ref()) {
            return true;
        }
        heard(&line);
        said.push_str(&line);
        said.push('\n');
    }
    false
}

/// Waits for a command run through `pkexec` to end and says how it did.
async fn finished(child: &gio::Subprocess, said: String) -> Ended {
    if child.wait_future().await.is_err() {
        return Ended::Unstarted;
    }
    match (child.has_exited(), child.exit_status()) {
        (true, 0) => Ended::Done,
        // pkexec's own answers: the person closed the card, or the system said no.
        (true, 126) => Ended::Dismissed,
        (true, 127) => Ended::Denied,
        _ => Ended::Failed(said),
    }
}

/// Runs a command as the administrator through `pkexec`, which asks for the
/// person's password on the card. `ask` is what the card says. `heard` gets
/// each line the command prints as it comes: the first one means the
/// password was taken and the work has begun.
pub async fn elevated(
    expected: &Expected,
    ask: Ask,
    command: &[String],
    heard: &mut dyn FnMut(&str),
) -> Ended {
    let launcher = gio::SubprocessLauncher::new(
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE,
    );
    let mut line: Vec<&OsStr> = vec![OsStr::new("pkexec")];
    line.extend(command.iter().map(OsStr::new));
    let Ok(child) = launcher.spawn(&line) else {
        return Ended::Unstarted;
    };
    // The card for exactly this process says what it does, in the desktop's words.
    let pid = child.identifier().and_then(|pid| pid.parse::<u32>().ok());
    expected.replace(pid.map(|pid| (pid, ask)));
    let mut said = String::new();
    if let Some(pipe) = child.stdout_pipe() {
        listened(&gio::DataInputStream::new(&pipe), &mut said, heard, None).await;
    }
    let ended = finished(&child, said).await;
    expected.take();
    ended
}

/// The shell by its full path, for the one step below.
const SHELL: &str = "/usr/bin/bash";

/// What the step below prints once it has the person's password and has
/// installed what it was given first.
const READY: &str = "::colibrium ready";

/// What runs as the administrator for a community build, so that the
/// password is asked once, before the build. pacman installs what the build
/// needs. Then the step waits to be handed the package that was built, and
/// pacman installs that. Handed nothing, it installs nothing more. It runs
/// nothing but pacman, and nothing of the recipe's.
const WAITING: &str = r#"if [ "$#" -gt 0 ]; then
    /usr/bin/pacman -S --needed --asdeps --noconfirm -- "$@" </dev/null || exit 1
fi
echo "::colibrium ready"
IFS= read -r file || exit 0
case "$file" in
    /*.pkg.tar*) exec /usr/bin/pacman -U --noconfirm -- "$file" </dev/null ;;
esac
exit 1"#;

/// An administrator step the person has allowed, which waits to be handed
/// a package to install. Let go of, it ends with nothing more installed.
pub struct Held {
    child: gio::Subprocess,
    lines: gio::DataInputStream,
}

/// Asks for the person's password on the card, installs `first` from Arch
/// Linux with it, and keeps the step waiting for a package built later.
/// `heard` gets what pacman prints while it installs `first`.
pub async fn hold(
    expected: &Expected,
    ask: Ask,
    first: &[String],
    heard: &mut dyn FnMut(&str),
) -> Result<Held, Ended> {
    // The word after the script is its own name. What follows is what to install first.
    let mut line: Vec<&OsStr> = ["pkexec", SHELL, "-c", WAITING, "colibrium"]
        .map(OsStr::new)
        .to_vec();
    line.extend(first.iter().map(OsStr::new));
    waiting(expected, ask, &line, heard).await
}

/// Starts the step with the command that runs it, and waits until it is ready.
async fn waiting(
    expected: &Expected,
    ask: Ask,
    line: &[&OsStr],
    heard: &mut dyn FnMut(&str),
) -> Result<Held, Ended> {
    let flags = gio::SubprocessFlags::STDIN_PIPE
        | gio::SubprocessFlags::STDOUT_PIPE
        | gio::SubprocessFlags::STDERR_MERGE;
    let child = gio::SubprocessLauncher::new(flags).spawn(line);
    let child = child.map_err(|_| Ended::Unstarted)?;
    let pid = child.identifier().and_then(|pid| pid.parse::<u32>().ok());
    expected.replace(pid.map(|pid| (pid, ask)));
    let lines = child
        .stdout_pipe()
        .map(|pipe| gio::DataInputStream::new(&pipe));
    let mut said = String::new();
    let ready = match &lines {
        Some(lines) => listened(lines, &mut said, heard, Some(READY)).await,
        None => false,
    };
    expected.take();
    match lines {
        Some(lines) if ready => Ok(Held { child, lines }),
        _ => Err(finished(&child, said).await),
    }
}

impl Held {
    /// Hands over the package that was built. pacman installs it, and
    /// `heard` gets what it prints.
    pub async fn install(self, file: &str, heard: &mut dyn FnMut(&str)) -> Ended {
        let handed = self.child.stdin_pipe().is_some_and(|line| {
            let told = line.write_all(format!("{file}\n").as_bytes(), gio::Cancellable::NONE);
            told.is_ok() && line.close(gio::Cancellable::NONE).is_ok()
        });
        if !handed {
            return Ended::Unstarted;
        }
        let mut said = String::new();
        listened(&self.lines, &mut said, heard, None).await;
        finished(&self.child, said).await
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // With its line closed the step reads nothing, and ends.
        if let Some(line) = self.child.stdin_pipe() {
            let _ = line.close(gio::Cancellable::NONE);
        }
    }
}

/// Answers on the session bus for as long as the returned id is kept.
/// `apps` is the folder of installed apps, to name whoever asks.
pub fn listen(apps: PathBuf, expected: Expected) -> gio::OwnerId {
    let node = gio::DBusNodeInfo::for_xml(INTERFACE).expect("expected a valid interface");
    let interface = node
        .lookup_interface(CALLS)
        .expect("expected the interface just described");
    let working: Rc<Cell<bool>> = Rc::default();
    let tell = Tell::default();
    let seeker = Rc::new(aur::seeker());
    build::clear_all();
    let acquired = move |bus: gio::DBusConnection, _: &str| {
        let (apps, expected, working) = (apps.clone(), expected.clone(), working.clone());
        let (seeker, tell) = (seeker.clone(), tell.clone());
        tell.0.bus.replace(Some(bus.clone()));
        let registered = bus
            .register_object(PATH, &interface)
            .method_call(move |bus, sender, _, _, method, input, reply| {
                if method == "Community" {
                    // A search changes nothing, so it does not wait for a change to finish.
                    let query = input.child_value(0).str().unwrap_or("").to_owned();
                    let (apps, seeker) = (apps.clone(), seeker.clone());
                    let sender = sender.map(str::to_owned);
                    glib::spawn_future_local(async move {
                        let allowed = match sender.as_deref() {
                            Some(sender) => asker(&bus, sender, &apps, access::COMMUNITY).await,
                            None => None,
                        };
                        if allowed.is_none() {
                            let why = "Only an app you let search the community's packages can ask for this.";
                            return reply.return_dbus_error(REFUSED, why);
                        }
                        match aur::search(&seeker, &query).await {
                            Ok(rows) => reply.return_value(Some(&(rows.to_string(),).to_variant())),
                            Err(why) => reply.return_dbus_error(FAILED, &why),
                        }
                    });
                    return;
                }
                if method == "Follow" {
                    let (apps, tell) = (apps.clone(), tell.clone());
                    let sender = sender.map(str::to_owned);
                    glib::spawn_future_local(async move {
                        let allowed = match sender.as_deref() {
                            Some(sender) => asker(&bus, sender, &apps, access::CHANGE).await,
                            None => None,
                        };
                        let Some(sender) = sender.filter(|_| allowed.is_some()) else {
                            let why = "Only an app you let install and remove software can follow a change.";
                            return reply.return_dbus_error(REFUSED, why);
                        };
                        reply.return_value(Some(&(tell.follow(&sender),).to_variant()));
                    });
                    return;
                }
                // `None` is a community build, which is made before it is installed.
                let work = match method {
                    "Install" => Some(Work::Install),
                    "Remove" => Some(Work::Remove),
                    "Build" => None,
                    _ => {
                        return reply
                            .return_error(gio::IOErrorEnum::NotSupported, "No such method.");
                    }
                };
                let package = input.child_value(0).str().unwrap_or("").to_owned();
                if working.replace(true) {
                    let busy = "Another change is still running. Try again when it is done.";
                    return reply.return_dbus_error(BUSY, busy);
                }
                let sender = sender.map(str::to_owned);
                let (apps, expected, working) = (apps.clone(), expected.clone(), working.clone());
                let (seeker, tell) = (seeker.clone(), tell.clone());
                glib::spawn_future_local(async move {
                    let sender = sender.as_deref();
                    let named = match work {
                        Some(Work::Install) => "install",
                        Some(Work::Remove) => "remove",
                        None => "build",
                    };
                    tell.begin(named, &package);
                    let done = match work {
                        Some(work) => {
                            change(&bus, sender, &apps, &expected, &tell, work, package).await
                        }
                        None => {
                            community(&bus, sender, &apps, &expected, &tell, &seeker, package).await
                        }
                    };
                    tell.end();
                    working.set(false);
                    match done {
                        Ok(()) => reply.return_value(None),
                        Err((name, why)) => reply.return_dbus_error(name, &why),
                    }
                });
            })
            .build();
        if registered.is_err() {
            eprintln!("Could not take requests to install and remove software.");
        }
    };
    gio::bus_own_name(
        gio::BusType::Session,
        NAME,
        gio::BusNameOwnerFlags::NONE,
        acquired,
        |_, _| {},
        |_, _| eprintln!("Another service already installs and removes software."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// The waiting step with a stand-in for pacman, which writes down what
    /// it was told and fails when told to install `broken`. Gives the
    /// folder it works in and the command that runs the step.
    fn stand_in(name: &str) -> (PathBuf, Vec<String>) {
        let folder = std::env::temp_dir().join(format!("clbr-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (pacman, told) = (folder.join("pacman"), folder.join("told"));
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> {}\necho \"pacman $*\"\ncase \"$*\" in *broken*) exit 1;; esac\n",
            told.display()
        );
        fs::write(&pacman, script).unwrap();
        let script = WAITING.replace(PACMAN, &format!("/bin/sh {}", pacman.display()));
        let line = [SHELL, "-c", &script, "colibrium"].map(String::from);
        (folder, line.to_vec())
    }

    fn card() -> Ask {
        Ask {
            title: String::new(),
            lines: Vec::new(),
            note: String::new(),
            act: String::new(),
        }
    }

    /// Runs the step with `first` to install, then `after` with it once it is ready.
    fn held<T>(
        name: &str,
        first: &[&str],
        after: impl AsyncFnOnce(Result<Held, Ended>, &mut dyn FnMut(&str)) -> T,
    ) -> (T, String, String) {
        let (folder, mut line) = stand_in(name);
        line.extend(first.iter().map(|each| (*each).to_owned()));
        let line: Vec<&OsStr> = line.iter().map(OsStr::new).collect();
        let mut printed = String::new();
        let mut heard = |line: &str| printed.push_str(&format!("{line}\n"));
        // A loop of its own, since tests run side by side.
        let done = glib::MainContext::new().block_on(async {
            let step = waiting(&Expected::default(), card(), &line, &mut heard).await;
            after(step, &mut heard).await
        });
        let told = fs::read_to_string(folder.join("told")).unwrap_or_default();
        let _ = fs::remove_dir_all(folder);
        (done, told, printed)
    }

    #[test]
    fn the_waiting_step_installs_what_is_needed_then_what_it_is_handed() {
        let (ended, told, printed) = held("both", &["gcc", "fakeroot"], async |step, heard| {
            let step = step.ok().expect("expected the step to be ready");
            step.install("/build/out/thing-1-1-x86_64.pkg.tar.zst", heard)
                .await
        });
        assert!(matches!(ended, Ended::Done));
        let lines = "-S --needed --asdeps --noconfirm -- gcc fakeroot\n-U --noconfirm -- /build/out/thing-1-1-x86_64.pkg.tar.zst\n";
        assert_eq!(told, lines);
        // Whoever follows hears pacman, and not the step saying it is ready.
        assert!(printed.starts_with("pacman -S") && printed.contains("pacman -U"));
        assert!(!printed.contains(READY));
    }

    #[test]
    fn the_waiting_step_let_go_of_installs_nothing() {
        let (ended, told, _) = held("dropped", &[], async |step, _| {
            let step = step.ok().expect("expected the step to be ready");
            let child = step.child.clone();
            drop(step);
            let _ = child.wait_future().await;
            child.exit_status()
        });
        assert_eq!((ended, told.as_str()), (0, ""));
    }

    #[test]
    fn the_waiting_step_stops_when_what_is_needed_cannot_be_installed() {
        let (ended, told, _) = held("broken", &["broken"], async |step, _| step.err());
        let Some(Ended::Failed(said)) = ended else {
            panic!("expected the step to fail");
        };
        assert!(said.contains("pacman -S") && !told.contains("-U"));
    }

    #[test]
    fn the_waiting_step_installs_only_a_package_file_by_its_full_path() {
        for odd in ["/etc/passwd", "out/thing.pkg.tar.zst", ""] {
            let (ended, told, _) = held("odd", &[], async |step, heard| {
                let step = step.ok().expect("expected the step to be ready");
                step.install(odd, heard).await
            });
            assert!(matches!(ended, Ended::Failed(_)), "{odd}");
            assert_eq!(told, "", "{odd}");
        }
    }

    fn plan(all: &[&str], download: u64) -> Plan {
        Plan {
            package: "galculator".to_owned(),
            about: "GTK+ based scientific calculator".to_owned(),
            repo: Some("extra".to_owned()),
            all: all.iter().map(|name| (*name).to_owned()).collect(),
            download,
        }
    }

    #[test]
    fn names_the_app_from_its_service() {
        let own = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-app-software-134162.service\n";
        assert_eq!(app_of(own), Some("software"));
        let dashed =
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-app-my-app-7.service";
        assert_eq!(app_of(dashed), Some("my-app"));
        for other in [
            "0::/user.slice/user-1000.slice/session-32.scope",
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-host.service",
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-app-software.service",
            "0::/user.slice/user-1000.slice/user@1000.service/app.slice/clbr-app--1.service",
            "",
        ] {
            assert_eq!(app_of(other), None, "{other}");
        }
    }

    #[test]
    fn the_card_says_everything_an_install_brings() {
        let said = ask(
            Work::Install,
            &plan(&["libquadmath", "galculator"], 347_255),
            "Software",
        );
        assert_eq!(said.title, "Install galculator?");
        let lines = [
            "GTK+ based scientific calculator",
            "From Arch Linux, extra. 340 KB to download.",
            "Also installs 1 package it needs: libquadmath.",
        ];
        assert_eq!(said.lines, lines);
        assert_eq!(said.note, "Software asked for this.");
        assert_eq!(said.act, "Install");
    }

    #[test]
    fn the_card_says_everything_a_removal_takes() {
        let alone = ask(Work::Remove, &plan(&["galculator"], 0), "Software");
        assert_eq!(alone.title, "Remove galculator?");
        assert_eq!(alone.lines, ["GTK+ based scientific calculator"]);
        let many: Vec<String> = (1..=9).map(|n| format!("lib{n}")).collect();
        let mut all: Vec<&str> = many.iter().map(String::as_str).collect();
        all.push("galculator");
        let crowd = ask(Work::Remove, &plan(&all, 0), "Software");
        let line = "Also removes 9 packages nothing else needs: lib1, lib2, lib3, lib4, lib5, lib6 and 3 more.";
        assert_eq!(crowd.lines[1], line);
        assert_eq!(crowd.act, "Remove");
    }
}
