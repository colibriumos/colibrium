//! Starts a program that is not the desktop's own, held apart from the
//! desktop: see [`colibrium::wrap`] for what it may and may not reach.
//!
//!   wrap <this start's folder> <program.desktop> -- <command...>
//!
//! It makes the display socket and the filtered buses, then becomes
//! `bwrap`. If any of that fails the program is not started at all, and the
//! person is told why.
use colibrium::{hyprland, notes, programs, wrap};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, BufRead, BufReader, ErrorKind, Read},
    os::{
        fd::{AsFd, AsRawFd},
        unix::{
            fs::{DirBuilderExt, PermissionsExt},
            net::{UnixListener, UnixStream},
            process::CommandExt,
        },
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::wl_registry,
};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};

/// How long the buses may take to answer.
const PATIENCE: Duration = Duration::from_secs(5);

struct Display;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Display {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(Display: WpSecurityContextManagerV1);
delegate_noop!(Display: WpSecurityContextV1);

/// Lets a descriptor pass to the program this one starts or becomes.
fn inherited(fd: &impl AsRawFd) -> io::Result<()> {
    // SAFETY: the descriptor is open for as long as `fd` is borrowed.
    match unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, 0) } {
        -1 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// A folder only the person can look into.
fn private(folder: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))
}

/// Opens a display socket on which the compositor treats every program as
/// held apart, and keeps taking programs for as long as the other end of
/// `lasts` is open.
fn display(socket: &Path, id: &str, start: &str, lasts: &UnixStream) -> Result<(), &'static str> {
    let refused = "The compositor could not give it a display of its own.";
    let connection =
        Connection::connect_to_env().map_err(|_| "There is no display to open it on.")?;
    let (globals, mut queue) = registry_queue_init::<Display>(&connection).map_err(|_| refused)?;
    let handle = queue.handle();
    let manager: WpSecurityContextManagerV1 = globals
        .bind(&handle, 1..=1, ())
        .map_err(|_| "This compositor cannot hold a program apart.")?;
    let _ = fs::remove_file(socket);
    let listener = UnixListener::bind(socket).map_err(|_| refused)?;
    let context = manager.create_listener(listener.as_fd(), lasts.as_fd(), &handle, ());
    context.set_sandbox_engine("dev.colibrium".to_owned());
    context.set_app_id(id.strip_suffix(programs::ENDING).unwrap_or(id).to_owned());
    context.set_instance_id(start.to_owned());
    context.commit();
    queue.roundtrip(&mut Display).map_err(|_| refused)?;
    Ok(())
}

/// Starts the filter both buses go through, and waits until it answers.
fn buses(
    places: &wrap::Places,
    id: &str,
    inside: &mut UnixStream,
    outside: &UnixStream,
) -> Result<(), &'static str> {
    let failed = "Its link to other programs could not be set up.";
    let run = &places.run;
    let session = env::var("DBUS_SESSION_BUS_ADDRESS")
        .ok()
        .filter(|address| !address.is_empty());
    let session = session.unwrap_or_else(|| format!("unix:path={}", run.join("bus").display()));
    // The filter keeps its end. This program's own copy stays closed to others.
    let ready = outside.try_clone().map_err(|_| failed)?;
    inherited(&ready).map_err(|_| failed)?;
    let mut filter = Command::new("xdg-dbus-proxy")
        .args(wrap::proxy(places, id, &session, ready.as_raw_fd()))
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "xdg-dbus-proxy is not installed.")?;
    drop(ready);
    // What the filter refuses is read by a copy of this program, which
    // stays when this one has become the sandbox, and tells the person if
    // the program ends over a refusal.
    let written = filter.stdout.take().ok_or(failed)?;
    env::current_exe()
        .and_then(|me| {
            Command::new(me)
                .args(["--watch", id])
                .stdin(written)
                .spawn()
        })
        .map_err(|_| failed)?;
    inside
        .set_read_timeout(Some(PATIENCE))
        .map_err(|_| failed)?;
    inside.read_exact(&mut [0]).map_err(|_| failed)?;
    inside.set_read_timeout(None).map_err(|_| failed)
}

/// The value of a variable that holds an absolute path.
fn path(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Sets everything up and becomes `bwrap`. Returns only if it could not.
fn start(mine: &Path, id: &str, command: &[OsString]) -> &'static str {
    let (Some(run), Some(home)) = (path("XDG_RUNTIME_DIR"), path("HOME")) else {
        return "The session has no folder of its own.";
    };
    let shown = env::var("WAYLAND_DISPLAY").unwrap_or_default();
    let Some(name) = Path::new(&shown).file_name().and_then(|name| name.to_str()) else {
        return "There is no display to open it on.";
    };
    let desktop = env::current_exe()
        .ok()
        .and_then(|file| Some(file.parent()?.to_owned()));
    let Some(desktop) = desktop else {
        return "The desktop could not find its own files.";
    };
    let (state, config) = (path("XDG_STATE_HOME"), path("XDG_CONFIG_HOME"));
    let guarded = wrap::guarded(&desktop, &home, state.as_deref(), config.as_deref());
    let places = wrap::Places::new(&run, mine, id, name, guarded);
    // A folder that is not there cannot be made read-only, and the program
    // could then make it. So each is made first.
    let made = places.guarded[1..].iter().try_for_each(fs::create_dir_all);
    if made
        .and_then(|()| private(mine))
        .and_then(|()| private(&places.kept))
        .is_err()
    {
        return "The desktop could not make the folders it needs.";
    }
    // One end stays with the program's processes. When the last of them is
    // gone the other end says so, and the display socket and the filter end.
    let Ok((mut inside, outside)) = UnixStream::pair() else {
        return "The desktop could not make the folders it needs.";
    };
    let instance = mine
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(id);
    if let Err(why) = display(&mine.join("display"), id, instance, &outside) {
        return why;
    }
    if let Err(why) = buses(&places, id, &mut inside, &outside) {
        return why;
    }
    drop(outside);
    if inherited(&inside).is_err() {
        return "Its link to other programs could not be set up.";
    }
    let _ = Command::new("bwrap")
        .args(wrap::sandbox(&places, inside.as_raw_fd(), command))
        .exec();
    "bubblewrap is not installed."
}

/// How soon after a refusal a program has to end for the two to be told
/// to the person as one thing.
const SOON: Duration = Duration::from_secs(5);

/// How long a program may take to show its first window before the person
/// is told that it is still starting.
const SLOW: Duration = Duration::from_secs(4);

/// What has been seen of a program since it was started.
#[derive(Default)]
struct Seen {
    /// It has shown a window.
    shown: bool,
    /// The notice that says it is still starting, while that is up.
    starting: Option<String>,
    /// That notice was put up at some point.
    told: bool,
}

/// The start a process belongs to. Without a process, this one's own.
fn group(pid: Option<u32>) -> Option<String> {
    let file = pid.map_or_else(
        || "/proc/self/cgroup".to_owned(),
        |pid| format!("/proc/{pid}/cgroup"),
    );
    wrap::group(&fs::read_to_string(file).ok()?).map(str::to_owned)
}

/// Whether any window belongs to this start. Hyprland names the process
/// behind each window, and the kernel says which start a process is in, so
/// a program cannot pass another's window off as its own.
fn showing(mine: &str) -> bool {
    let mine = Some(mine);
    hyprland::windows().is_some_and(|pids| {
        pids.into_iter()
            .any(|pid| group(Some(pid)).as_deref() == mine)
    })
}

/// Waits for the program's first window. A program that takes longer than
/// `SLOW` over it is one the person would take for not having started, so
/// they are told it is still starting, and that notice goes when the window
/// comes. It waits on what Hyprland announces and does not look in between.
fn look(id: &str, seen: &Mutex<Seen>) {
    let (Some(mine), Ok(events)) = (group(None), hyprland::events()) else {
        return;
    };
    let began = Instant::now();
    let mut lines = BufReader::new(&events);
    let mut line = String::new();
    // A window that has just opened is looked for once more a moment later,
    // in case Hyprland did not yet know whose it is.
    let mut again = false;
    loop {
        let told = {
            let Ok(mut seen) = seen.lock() else { return };
            if showing(&mine) {
                seen.shown = true;
                if let Some(notice) = seen.starting.take() {
                    untell(&notice);
                }
                return;
            }
            if !seen.told && began.elapsed() >= SLOW {
                seen.starting = starting(id);
                seen.told = true;
            }
            seen.told
        };
        // Until a window opens, or until the program has been slow.
        loop {
            let left = SLOW.saturating_sub(began.elapsed());
            let wait = match (again, told) {
                (true, _) => Some(Duration::from_millis(500)),
                (false, true) => None,
                (false, false) => Some(left.max(Duration::from_millis(1))),
            };
            if events.set_read_timeout(wait).is_err() {
                return;
            }
            match lines.read_line(&mut line) {
                Ok(0) => return,
                Ok(_) => {
                    let opened = line.starts_with("openwindow>>");
                    line.clear();
                    if opened {
                        again = true;
                        break;
                    }
                }
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    again = false;
                    break;
                }
                Err(_) => return,
            }
        }
    }
}

/// Whether this start's first process ended badly, as systemd has it.
fn failed() -> bool {
    let Some(mine) = group(None) else {
        return false;
    };
    let shown = Command::new("systemctl")
        .args(["--user", "show", &mine])
        .args([
            "-p",
            "MainPID",
            "-p",
            "ExecMainCode",
            "-p",
            "ExecMainStatus",
        ])
        .output();
    shown.is_ok_and(|shown| wrap::failed(&String::from_utf8_lossy(&shown.stdout)) == Some(true))
}

/// Reads what the filter writes until the program has ended, and looks for
/// the program's first window meanwhile. The person is told when a program
/// is slow to show a window, and when one ends without ever having shown
/// one after being slow or ending badly. If the program was refused a name
/// and ended straight after, that is told as the reason: a program that
/// lets only one copy of itself run asks for a name to tell by, and many end
/// without a word when they do not get it.
fn watch(id: &str) {
    // When the person closes a program from the bar, the service manager
    // asks every process of the start to end, this one too. It stays until
    // the filter has ended, so that it can take its notice away, and the
    // filter ends with the program.
    // SAFETY: setting a signal to be ignored touches no memory of ours.
    unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    let seen = Arc::new(Mutex::new(Seen::default()));
    {
        let (id, seen) = (id.to_owned(), seen.clone());
        thread::spawn(move || look(&id, &seen));
    }
    let mut last: Option<(String, Instant)> = None;
    for line in io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Some(name) = wrap::refused(&line) {
            last = Some((name.to_owned(), Instant::now()));
        }
    }
    let Ok(mut seen) = seen.lock() else { return };
    if let Some(notice) = seen.starting.take() {
        untell(&notice);
    }
    if let Some((name, _)) = last.filter(|(_, when)| when.elapsed() < SOON) {
        let body = format!(
            "It asked to be known to other programs as {name}, and the desktop does not let \
             it take that name. Some programs that run only one copy of themselves close \
             when that happens."
        );
        tell(id, "closed as soon as it opened", &body);
    } else if !seen.shown && (seen.told || failed()) {
        let body = "It ended by itself before any window appeared. The desktop did not stop it.";
        tell(id, "closed without showing a window", body);
    }
}

/// What the person calls a program.
fn called(id: &str) -> String {
    programs::find(id).map_or_else(|| id.to_owned(), |program| program.name)
}

/// Says that a program is still starting, in a notice that stays until it
/// is taken away. The desktop keeps its notices in a folder a wrapped
/// program cannot reach, so no program can put up one that stays. Gives
/// what the notice is taken away by.
fn starting(id: &str) -> Option<String> {
    let title = format!("{} is still starting", called(id));
    let body = "It has not shown a window yet. The first start of some programs takes a \
                while: they fetch or set up their own files.";
    notes::pin(&notes::dir()?, None, "Colibrium", &title, body).ok()
}

/// Takes that notice away again.
fn untell(notice: &str) {
    if let Some(dir) = notes::dir() {
        notes::dismiss(&dir, notice);
    }
}

/// Says on the desktop what became of a program, and why.
fn tell(id: &str, what: &str, body: &str) {
    let title = format!("{} {what}", called(id));
    let _ = Command::new("busctl")
        .args([
            "--user",
            "call",
            "org.freedesktop.Notifications",
            "/org/freedesktop/Notifications",
        ])
        .args([
            "org.freedesktop.Notifications",
            "Notify",
            "susssasa{sv}i",
            "--",
        ])
        .args(["Colibrium", "0", "", &title, body, "0", "0", "-1"])
        .status();
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    // `wrap --watch <program.desktop>` is the copy that reads the filter.
    let words: Vec<OsString> = env::args_os().skip(1).collect();
    if let [flag, id] = words.as_slice()
        && flag == "--watch"
    {
        if let Some(id) = id.to_str().filter(|id| programs::named(id)) {
            watch(id);
        }
        return ExitCode::SUCCESS;
    }
    let (mine, id) = (
        args.next().map(PathBuf::from),
        args.next().and_then(|id| id.into_string().ok()),
    );
    let dashes = args.next().is_some_and(|word| word == "--");
    let command: Vec<OsString> = args.collect();
    let (Some(mine), Some(id), true, false) = (mine, id, dashes, command.is_empty()) else {
        eprintln!("usage: wrap <this start's folder> <program.desktop> -- <command...>");
        return ExitCode::from(2);
    };
    if !mine.is_absolute() || !programs::named(&id) {
        eprintln!("wrap: expected an absolute folder and a program's name");
        return ExitCode::from(2);
    }
    let why = start(&mine, &id, &command);
    eprintln!("wrap: {id} was not started: {why}");
    let body =
        format!("{why} The desktop starts a program only where it cannot change the desktop.");
    tell(&id, "did not start", &body);
    ExitCode::FAILURE
}
