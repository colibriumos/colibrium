//! The command a person types to install an app from a repository on
//! GitHub, to remove one and to list what they installed.
//!
//!   clbr install github.com/<person>/<repository>[@<release>]
//!   clbr update  [<name, or where it came from>]
//!   clbr remove  <name, or where it came from>
//!   clbr list
//!
//! An agent's CLI starts one more, which no person types:
//!
//!   clbr mcp <socket>
//!
//! It is the desktop's MCP server. See [`colibrium::mcp`].
//!
//! Installing downloads a tagged release, reads it as data and runs
//! nothing from it. It says what the app asks for in the desktop's own
//! words and installs only after the person answered at the terminal,
//! into their own folder, with no password. A program the desktop wraps
//! cannot write that folder, so only the person installs.
use colibrium::{
    access::{self, State, Store},
    apps::{self, Apps},
    install::{self, Checked, File, Record, Records, Source},
    mcp, place,
};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

const USAGE: &str = "usage: clbr install github.com/<person>/<repository>[@<release>]
       clbr update [<name, or where it came from>]
       clbr remove <name, or where it came from>
       clbr access <name>
       clbr list";

/// What the downloads say they are. Nothing about the person or the computer.
const AGENT: &str = "colibrium";

/// Where the person's apps, the list of them and their answers are.
struct Mine {
    apps: Apps,
    /// The desktop's own apps, without the person's.
    ours: Apps,
    folder: PathBuf,
    records: Records,
    store: Store,
}

fn mine() -> Result<Mine, String> {
    let nowhere = "The session does not say where your folders are.";
    let ours = place::shared(apps::FOLDER).ok_or("The desktop is not installed.")?;
    Ok(Mine {
        apps: Apps::beside(&ours),
        ours: Apps::new(ours.clone(), None),
        folder: place::data(apps::FOLDER).ok_or(nowhere)?,
        records: Records::user().ok_or(nowhere)?,
        store: Store::user().ok_or(nowhere)?,
    })
}

/// Why a download gave nothing.
enum Missed {
    /// GitHub has no such file.
    Absent,
    Failed(String),
}

/// Downloads an archive and reads it as it arrives. Nothing is written
/// anywhere, and no more is read than an app may hold.
fn fetch(address: &str) -> Result<Vec<File>, Missed> {
    let failed = |why: &str| Missed::Failed(why.to_owned());
    let most = install::DOWNLOAD.to_string();
    let mut curl = Command::new("curl")
        .args(["--fail", "--location", "--silent", "--show-error"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--max-redirs", "5", "--max-time", "120"])
        .args([
            "--max-filesize",
            &most,
            "--user-agent",
            AGENT,
            "--",
            address,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| failed("curl, which downloads the app, is not installed."))?;
    let arriving = curl.stdout.take().expect("asked for curl's output");
    let gzip = Command::new("gzip")
        .arg("-dc")
        .stdin(Stdio::from(arriving))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut gzip) = gzip else {
        let _ = curl.kill();
        let _ = curl.wait();
        return Err(failed("gzip, which unpacks the app, is not installed."));
    };
    let unpacked = gzip.stdout.take().expect("asked for gzip's output");
    let mut unpacked = unpacked.take(2 * install::MOST.bytes);
    let files = install::unpack(&mut unpacked, install::MOST);
    // An archive is filled up with empty blocks after its end.
    let rest = match files.is_ok() {
        true => io::copy(&mut unpacked, &mut io::sink()).ok(),
        false => None,
    };
    // Closing this end stops both, if they have not ended already.
    drop(unpacked);
    let whole = gzip.wait().is_ok_and(|ended| ended.success());
    let mut said = String::new();
    if let Some(mut errors) = curl.stderr.take() {
        let _ = errors.read_to_string(&mut said);
    }
    let code = curl.wait().ok().and_then(|ended| ended.code());
    let said = said.trim().lines().next().unwrap_or_default();
    match (code, files) {
        // GitHub answered that there is no such file.
        (Some(22), _) => Err(Missed::Absent),
        (Some(63), _) => Err(Missed::Failed(format!(
            "The download is larger than {} MB.",
            install::DOWNLOAD / 1024 / 1024
        ))),
        (Some(0), Ok(files)) if whole && rest.is_some() => Ok(files),
        (Some(0), Ok(_)) => Err(failed("The download is cut short or is not an archive.")),
        // The archive was refused. Closing this end is what stopped curl.
        (Some(0 | 23), Err(why)) => Err(Missed::Failed(why)),
        _ => Err(Missed::Failed(format!(
            "GitHub could not be reached: {said}"
        ))),
    }
}

/// The newest release of a repository, by where GitHub sends its address.
fn newest(source: &Source) -> Result<String, String> {
    let asked = Command::new("curl")
        .args(["--silent", "--show-error", "--output", "/dev/null"])
        .args([
            "--proto",
            "=https",
            "--max-time",
            "30",
            "--user-agent",
            AGENT,
        ])
        .args(["--write-out", "%{http_code} %{redirect_url}", "--"])
        .arg(source.newest())
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "curl, which downloads the app, is not installed.".to_owned())?;
    let answer = String::from_utf8_lossy(&asked.stdout).into_owned();
    let (code, sent) = answer.split_once(' ').unwrap_or((answer.as_str(), ""));
    let from = source.from();
    match (asked.status.success(), code, source.sent_to(sent)) {
        (true, _, Some(tag)) => Ok(tag),
        (true, "404", _) => Err(format!("GitHub has no public repository at {from}.")),
        (true, "302", None) if sent.trim().ends_with("/releases") => Err(format!(
            "{from} has no release yet. An app is installed from a release its maker published."
        )),
        (true, _, None) => Err(format!(
            "GitHub did not say which release of {from} is the newest. Name one: {from}@<release>."
        )),
        (false, ..) => {
            let said = String::from_utf8_lossy(&asked.stderr);
            let said = said.trim().lines().next().unwrap_or_default().to_owned();
            Err(format!("GitHub could not be reached: {said}"))
        }
    }
}

/// A folder being filled, which goes away again unless the app is put in place.
struct Draft(Option<PathBuf>);

impl Draft {
    fn path(&self) -> &Path {
        self.0
            .as_deref()
            .expect("the draft is there until it is kept")
    }

    fn keep(mut self, at: &Path) -> io::Result<()> {
        let draft = self.0.take().expect("the draft is there until it is kept");
        fs::rename(&draft, at).inspect_err(|_| {
            let _ = fs::remove_dir_all(&draft);
        })
    }
}

impl Draft {
    /// Puts the draft where an app is, and takes the app that was there
    /// away. If the draft cannot be put there, the app is put back.
    fn replace(mut self, at: &Path) -> io::Result<()> {
        let draft = self.0.take().expect("the draft is there until it is kept");
        let old = PathBuf::from(format!("{}.old", draft.display()));
        let done = fs::rename(at, &old).and_then(|()| {
            fs::rename(&draft, at).inspect_err(|_| {
                let _ = fs::rename(&old, at);
            })
        });
        let _ = fs::remove_dir_all(match done {
            Ok(()) => &old,
            Err(_) => &draft,
        });
        done
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        if let Some(draft) = self.0.take() {
            let _ = fs::remove_dir_all(draft);
        }
    }
}

/// Asks the person at the terminal itself, so nothing that feeds this
/// command its input can answer for them.
fn answered(question: &str) -> Result<bool, String> {
    let none = "clbr asks before it installs, so it has to be run in a terminal.";
    let mut terminal = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| none.to_owned())?;
    write!(terminal, "{question} [y/N] ").map_err(|_| none.to_owned())?;
    let mut answer = String::new();
    BufReader::new(terminal)
        .read_line(&mut answer)
        .map_err(|_| none.to_owned())?;
    Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// Downloads one release of an app and checks it, as data. Nothing is
/// written.
fn release(mine: &Mine, source: &Source, tag: &str) -> Result<(Vec<File>, Checked), String> {
    let from = source.from();
    println!("Downloading {from}, release {tag}.");
    // The app as its maker packed it, or else the repository's files at the release.
    let files = match fetch(&source.packed(tag)) {
        Ok(files) => files,
        Err(Missed::Failed(why)) => return Err(why),
        Err(Missed::Absent) => match fetch(&source.files(tag)) {
            Ok(files) => files,
            Err(Missed::Failed(why)) => return Err(why),
            Err(Missed::Absent) => return Err(format!("{from} has no release called {tag}.")),
        },
    };
    let files = install::rooted(files)?;
    let checked = install::check(&files)?;
    // An app that took the name of Software or System could ask for what
    // the person would give only to those.
    // A sidebar-only app has no launcher page, but its name is reserved too.
    let name = checked.name.to_lowercase();
    if mine
        .ours
        .roots()
        .iter()
        .any(|root| access::manifest(root).name.trim().to_lowercase() == name)
    {
        return Err(format!(
            "It calls itself {}, as one of the desktop's own apps does. An installed app needs a name of its own.",
            checked.name
        ));
    }
    Ok((files, checked))
}

/// Writes an app's files into a folder beside the installed apps, where
/// the desktop does not look. It goes away again unless it is kept.
fn drafted(mine: &Mine, id: &str, files: &[File]) -> Result<Draft, String> {
    // A program the desktop wraps sees the folder and may not write it.
    let cannot = |why: io::Error| {
        format!(
            "Could not write {}: {why}. Run clbr from a terminal you opened yourself.",
            mine.folder.display()
        )
    };
    fs::create_dir_all(&mine.folder).map_err(cannot)?;
    let draft = Draft(Some(
        mine.folder.join(format!(".{id}.{}", std::process::id())),
    ));
    install::lay(draft.path(), files).map_err(cannot)?;
    Ok(draft)
}

/// Says what was downloaded, and what the desktop will refuse it.
fn describe(line: &str, files: &[File], checked: &Checked) {
    let bytes: usize = files.iter().map(|file| file.data.len()).sum();
    println!();
    println!("{line}");
    println!(
        "{} files, {}. Nothing in it was run.",
        files.len(),
        size(bytes)
    );
    println!();
    if !checked.unknown.is_empty() {
        println!(
            "It lists {}, which it will be refused: the desktop gives no such access to an installed app.",
            checked.unknown.join(", ")
        );
        println!();
    }
}

fn install(said: &str) -> Result<(), String> {
    let source = install::source(said).ok_or(
        "Expected where the app is: github.com/<person>/<repository>, with @<release> after it or not.",
    )?;
    let mine = mine()?;
    let (id, from) = (source.id(), source.from());
    if mine.apps.ours(&id) {
        return Err(format!("The desktop has an app of its own called {id}."));
    }
    let root = mine.folder.join(&id);
    match mine.records.get(&id) {
        Some(record) if record.from.eq_ignore_ascii_case(&from) => {
            return Err(format!(
                "It is installed already, release {}. To install it again, remove it first: clbr remove {id}",
                record.version
            ));
        }
        Some(record) => {
            return Err(format!(
                "An app from {} is installed under the same name, {id}. Remove that one first: clbr remove {id}",
                record.from
            ));
        }
        None if root.symlink_metadata().is_ok() => {
            return Err(format!(
                "{} is there already and clbr did not put it there. Nothing was changed.",
                root.display()
            ));
        }
        None => {}
    }
    let tag = match &source.tag {
        Some(tag) => tag.clone(),
        None => newest(&source)?,
    };
    let (files, checked) = release(&mine, &source, &tag)?;
    let cannot = |what: &str, why: io::Error| format!("Could not {what}: {why}.");
    let draft = drafted(&mine, &id, &files)?;
    // Answers left by an app that was once here under this name are not this app's.
    let answers = mine.store.dir().join(format!("{id}.json"));
    if answers.exists() {
        fs::remove_file(&answers).map_err(|why| cannot("clear old answers", why))?;
    }
    let manifest = access::manifest(draft.path());
    let name = &checked.name;
    let asked = access::asked(&mine.store, &id, &manifest);
    describe(
        &format!("{name}, release {tag}, from {from}"),
        &files,
        &checked,
    );
    match asked.is_empty() {
        true => println!("{name} asks for nothing on this computer."),
        false => {
            println!("{name} asks to:");
            for (_, words, _) in &asked {
                println!("  - {words}");
            }
        }
    }
    println!();
    let question = match asked.is_empty() {
        true => format!("Install {name}?"),
        false => {
            println!("You can turn each off later in System, under Access.");
            format!("Install {name} and allow this?")
        }
    };
    if !answered(&question)? {
        println!("Nothing was installed.");
        return Ok(());
    }
    draft
        .keep(&root)
        .map_err(|why| cannot("put the app in place", why))?;
    let record = Record {
        id: id.clone(),
        from,
        version: tag,
    };
    mine.records
        .set(&record)
        .map_err(|why| cannot("write down what was installed", why))?;
    mine.store
        .set_all(&id, asked.iter().map(|(kind, ..)| (*kind, State::Allowed)))
        .map_err(|why| cannot("keep your answer", why))?;
    println!("Installed {name}. To remove it and its data: clbr remove {id}");
    Ok(())
}

/// Brings one installed app to its newest release. A release that asks
/// for nothing new takes the place of the old one. One that asks for more,
/// or for other sites, is put in place only after the person said yes.
fn renew(mine: &Mine, record: &Record) -> Result<(), String> {
    let id = &record.id;
    let unreadable = "its line in the list of installed apps cannot be read";
    let source = install::source(&record.from).ok_or(unreadable)?;
    let root = mine.folder.join(id);
    if !root.join("app.json").is_file() {
        return Err(format!(
            "its files are gone. Remove it and install it again: clbr remove {id}"
        ));
    }
    let tag = newest(&source)?;
    if tag == record.version {
        println!("{id} is at its newest release, {tag}.");
        return Ok(());
    }
    let (files, checked) = release(mine, &source, &tag)?;
    let draft = drafted(mine, id, &files)?;
    let before = access::asked(&mine.store, id, &access::manifest(&root));
    let after = access::asked(&mine.store, id, &access::manifest(draft.path()));
    let (more, fewer) = (
        install::more(&before, &after),
        install::fewer(&before, &after),
    );
    let name = &checked.name;
    let line = format!(
        "{name}, release {} to {tag}, from {}",
        record.version, record.from
    );
    describe(&line, &files, &checked);
    match more.is_empty() {
        true => println!("It asks for nothing new."),
        false => {
            println!("The new release also asks to:");
            for (_, words, _) in &more {
                println!("  - {words}");
            }
            println!();
            println!("You can turn each off later in System, under Access.");
            if !answered(&format!("Update {name} and allow this?"))? {
                println!(
                    "Nothing was changed. {name} stays at release {}.",
                    record.version
                );
                return Ok(());
            }
        }
    }
    let cannot = |what: &str, why: io::Error| format!("could not {what}: {why}");
    let open = !running(id, &root).is_empty();
    draft
        .replace(&root)
        .map_err(|why| cannot("put the new release in place", why))?;
    let renewed = Record {
        version: tag.clone(),
        ..record.clone()
    };
    mine.records
        .set(&renewed)
        .map_err(|why| cannot("write down the new release", why))?;
    let grants = more.iter().map(|(kind, ..)| (*kind, State::Allowed));
    let removed = fewer.into_iter().map(|kind| (kind, State::Ask));
    mine.store
        .set_all(id, grants.chain(removed))
        .map_err(|why| cannot("update app access", why))?;
    println!("Updated {name} to release {tag}.");
    if open {
        println!("{name} is open: it shows the new release when it is opened again.");
    }
    Ok(())
}

fn update(said: Option<&str>) -> Result<(), String> {
    let mine = mine()?;
    let none = "No app you installed is called that. clbr list shows them.";
    let records = match said {
        Some(said) => vec![mine.records.named(said.trim()).ok_or(none)?],
        None => mine.records.all(),
    };
    if records.is_empty() {
        println!("You have installed no apps.");
        return Ok(());
    }
    // One app that cannot be updated does not keep the others from it.
    let mut failed = 0;
    for record in &records {
        if let Err(why) = renew(&mine, record) {
            eprintln!("clbr: {}: {why}", record.id);
            failed += 1;
        }
    }
    match failed {
        0 => Ok(()),
        _ => Err(format!(
            "{failed} of {} could not be updated.",
            records.len()
        )),
    }
}

/// The services of this app that run now: named as the desktop names
/// them, and started from the app's own folder.
fn running(id: &str, root: &Path) -> Vec<String> {
    let listed = Command::new("systemctl")
        .args(["--user", "list-units", "--plain", "--no-legend", "--all"])
        .arg(format!("clbr-app-{id}-*.service"))
        .output();
    let listed = listed.map(|listed| String::from_utf8_lossy(&listed.stdout).into_owned());
    let units = listed.unwrap_or_default();
    let units = units
        .lines()
        .filter_map(|line| line.split_whitespace().next());
    let from_here = |unit: &&str| {
        let shown = Command::new("systemctl")
            .args(["--user", "show", "-p", "ExecStart", "--value", unit])
            .output();
        let started = shown.map(|shown| String::from_utf8_lossy(&shown.stdout).into_owned());
        let folder = root.to_string_lossy();
        // The folder is one whole word of the command.
        started.is_ok_and(|started| {
            started
                .split(|c: char| c.is_whitespace() || c == ';')
                .any(|word| word == folder)
        })
    };
    units
        .filter(|unit| install::runs(id, unit))
        .filter(from_here)
        .map(str::to_owned)
        .collect()
}

fn remove(said: &str) -> Result<(), String> {
    let mine = mine()?;
    let none = "No app you installed is called that. clbr list shows them.";
    let record = mine.records.named(said.trim()).ok_or(none)?;
    let id = &record.id;
    // Never the desktop's own, and never a folder outside the person's apps.
    if mine.apps.ours(id) || !colibrium::app::valid(id) {
        return Err(none.to_owned());
    }
    let root = mine.folder.join(id);
    let name = match root.join("app.json").is_file() {
        true => access::manifest(&root).name,
        false => id.clone(),
    };
    for unit in running(id, &root) {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", &unit])
            .status();
    }
    let cannot = |what: &str, why: io::Error| format!("Could not remove {what}: {why}.");
    match fs::remove_dir_all(&root) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => {
            return Err(format!(
                "{} Run clbr from a terminal you opened yourself.",
                cannot("the app's files", why)
            ));
        }
        _ => {}
    }
    match fs::remove_file(mine.store.dir().join(format!("{id}.json"))) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => {
            return Err(cannot("your answers for it", why));
        }
        _ => {}
    }
    if let Some(data) = colibrium::appdata::folder(id)
        && data.exists()
    {
        fs::remove_dir_all(data).map_err(|why| cannot("the app's stored data", why))?;
    }
    mine.records
        .forget(id)
        .map_err(|why| cannot("it from the list", why))?;
    println!("Removed {name}, its files, stored data and access grants.");
    Ok(())
}

/// A headless app has no window in which to show an access card.
fn allow(said: &str) -> Result<(), String> {
    let mine = mine()?;
    let record = mine
        .records
        .named(said.trim())
        .ok_or("No such installed app.")?;
    let id = &record.id;
    let root = mine.folder.join(id);
    if !colibrium::app::valid(id) || mine.apps.ours(id) || root.is_symlink() {
        return Err("Not an installed app.".into());
    }
    let manifest = access::manifest(&root);
    let mut grants = Vec::new();
    for (kind, words, state) in access::asked(&mine.store, id, &manifest) {
        if state != State::Allowed && answered(&format!("Allow {id} to {words}?"))? {
            grants.push((kind, State::Allowed));
        }
    }
    mine.store.set_all(id, grants).map_err(|e| e.to_string())
}

/// Serves an agent's CLI on this program's input and output, and asks the
/// desktop for everything over the socket the desktop made for this talk.
/// Without the desktop at the other end there is nothing it can do.
fn serve(socket: &str) -> Result<(), String> {
    let gone = "The desktop is not listening. Ask from the Assistant in the drawer.";
    let desktop = UnixStream::connect(socket).map_err(|_| gone)?;
    let mut answers = BufReader::new(desktop.try_clone().map_err(|_| gone)?);
    let mut requests = desktop;
    let ask = |request: &serde_json::Value| {
        writeln!(requests, "{request}").map_err(|_| gone)?;
        let mut line = String::new();
        let read = (&mut answers).take(mcp::LINE as u64).read_line(&mut line);
        match read {
            Ok(n) if n > 0 => mcp::heard(&line),
            _ => Err(gone.to_owned()),
        }
    };
    mcp::serve(io::stdin().lock(), io::stdout().lock(), ask).map_err(|why| why.to_string())
}

fn list() -> Result<(), String> {
    let mine = mine()?;
    let all = mine.records.all();
    if all.is_empty() {
        println!(
            "You have installed no apps. clbr install github.com/<person>/<repository> installs one."
        );
        return Ok(());
    }
    for record in all {
        let root = mine.folder.join(&record.id);
        let name = match root.join("app.json").is_file() {
            true => access::manifest(&root).name,
            false => "(its files are gone)".to_owned(),
        };
        println!(
            "{}  {name}, release {}, from {}",
            record.id, record.version, record.from
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["install", said] => install(said),
        ["remove", said] => remove(said),
        ["access", said] => allow(said),
        ["update"] => update(None),
        ["update", said] => update(Some(said)),
        ["list"] => list(),
        ["mcp", socket] => serve(socket),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("clbr: {why}");
            ExitCode::FAILURE
        }
    }
}
