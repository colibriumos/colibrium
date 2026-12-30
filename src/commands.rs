//! Making an app out of a command of the terminal, and removing one. The
//! desktop's own Commands app asks for both, at the person's word.
//!
//! The app is a folder among the person's apps with a manifest that names
//! the command ([`crate::command`]) and a picture. Nothing a page hands
//! over is kept but the command and the name the person typed: the picture
//! is one the desktop found among the pictures of installed programs.
use crate::{access, apps::Apps, command, items, made, programs, sites};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

/// The desktop's icon for a command with no picture of its own.
const PLAIN: &str = "square-terminal";

/// What looking at a command found.
#[derive(Clone, Debug, PartialEq)]
pub struct Looked {
    /// The command, as it will be run.
    pub command: String,
    /// What to call the app, unless the person says otherwise.
    pub name: String,
    /// The program it starts, when that is plain to see.
    pub program: Option<String>,
    /// The file that holds the program's picture.
    pub picture: Option<PathBuf>,
}

impl Looked {
    /// The picture, with the name of the file an app keeps it in.
    fn kept(&self) -> Option<(&'static str, Vec<u8>)> {
        let file = self.picture.as_ref()?;
        let name = match file.extension()?.to_str()? {
            "svg" => "icon.svg",
            "png" => "icon.png",
            _ => return None,
        };
        let small = fs::metadata(file).is_ok_and(|about| about.len() <= items::ICON);
        let data = fs::read(file).ok().filter(|_| small)?;
        (name == "icon.svg" || sites::picture(&data)).then_some((name, data))
    }

    /// What the page is told: the picture as an address it can show.
    pub fn said(&self) -> Value {
        let picture = self.kept().map(|(file, data)| {
            let kind = if file == "icon.svg" { "svg+xml" } else { "png" };
            format!(
                "data:image/{kind};base64,{}",
                gtk::glib::base64_encode(&data)
            )
        });
        json!({ "command": self.command, "name": self.name, "program": self.program,
            "picture": picture, "glyph": PLAIN })
    }
}

/// A word with its first letter made a capital: `btop` is `Btop`.
fn capital(word: &str) -> String {
    let mut letters = word.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Looks at a command among the programs given: what it starts, what that
/// is called and its picture. A program that says what it is called is
/// believed, and any other is called by its own word.
fn look_among(command: &str, all: &[programs::Program]) -> Looked {
    let program = command::program(command).map(command::bare);
    let starts = |entry: &&programs::Program| {
        let first = entry.command.first().map(|first| command::bare(first));
        first.is_some() && first == program
    };
    let entry = all.iter().find(starts);
    let name = entry.and_then(|entry| made::called(&entry.name));
    let name = name.or_else(|| program.and_then(|word| made::called(&capital(word))));
    let icon = entry.map(|entry| entry.icon.as_str()).or(program);
    Looked {
        command: command.to_owned(),
        name: name.unwrap_or_else(|| "Command".to_owned()),
        program: program.map(str::to_owned),
        picture: icon.and_then(programs::picture),
    }
}

/// Looks at a command among the programs installed.
pub fn look(command: &str) -> Looked {
    look_among(command, &programs::installed())
}

/// What a shell says when it finds a program, and when it does not.
const SAYS: (&str, &str) = ("clbr-found", "clbr-lost");

/// What a shell is asked, to learn whether it finds a program. The word is
/// a plain one ([`command::program`]), so it is no more than a name there.
/// The shell answers with a word of its own, since what it ends with may
/// be what the person's settings ended with.
pub fn asks(program: &str) -> String {
    let (found, lost) = SAYS;
    format!("command -v {program} >/dev/null 2>&1 && echo {found} || echo {lost}")
}

/// Whether the shell found the program, from what it wrote. Nothing when
/// it never said: then there is no telling, and the command is not refused.
pub fn answered(said: &str) -> Option<bool> {
    let lines = said.lines().rev().map(str::trim);
    let mut says = lines.filter_map(|line| match line {
        line if line == SAYS.0 => Some(true),
        line if line == SAYS.1 => Some(false),
        _ => None,
    });
    says.next()
}

/// The folder of the person's app by this name if it is a command, with
/// what its manifest says.
fn mine(apps: &Apps, id: &str) -> Option<(PathBuf, access::Manifest)> {
    made::folder(apps, id).filter(|(_, manifest)| manifest.command.is_some())
}

/// Whether a person has made an app of a command under this name.
pub fn made(apps: &Apps, id: &str) -> bool {
    mine(apps, id).is_some()
}

/// Every command the person made an app of: what the list of apps says of
/// each, and the command.
pub fn list(apps: &Apps) -> Value {
    let all = access::installed(apps).into_iter();
    let commands = all.filter_map(|(id, manifest)| {
        let command = manifest.command.as_ref()?;
        let (root, _) = mine(apps, &id)?;
        let mut brief = made::brief(&id, &root, &manifest);
        brief["command"] = json!(command);
        Some(brief)
    });
    commands.collect()
}

/// Writes the app: a folder among the person's apps with the name, the
/// command and the picture found for it. Answers with the folder's name.
pub fn add(apps: &Apps, name: &str, found: &Looked) -> Result<String, String> {
    let lost = "The desktop could not find the folder your apps are kept in.";
    let name = made::called(name).ok_or("Give it a name.")?;
    let command = command::line(&found.command).ok_or("That is not a command.")?;
    if let Some(why) = made::taken(apps, &name) {
        return Err(why);
    }
    let program = found.program.as_deref().unwrap_or("command");
    let id = made::id(apps, command::START, &[&name, program, "command"], &|_| {
        false
    });
    let id = id.ok_or(lost)?;
    let picture = found.kept();
    // The command stands beside the app's name wherever the app is listed,
    // so a row never says less than what it runs.
    let about: String = command.chars().take(100).collect();
    let manifest = json!({ "name": name, "about": about, "words": ["terminal", "command", program],
        "icon": picture.as_ref().map_or(PLAIN, |(file, _)| file), "command": command });
    let picture = picture
        .as_ref()
        .map(|(file, data)| (*file, data.as_slice()));
    made::lay(apps, &id, &manifest, picture)?;
    Ok(id)
}

/// Takes the app away: closes it if it is open, which ends what it runs,
/// and removes its folder. Answers with what it was called.
pub fn remove(apps: &Apps, id: &str) -> Result<String, String> {
    take(apps, id, &made::stop)
}

fn take(apps: &Apps, id: &str, stop: &dyn Fn(&str)) -> Result<String, String> {
    let none = "No command of yours is an app under that name.";
    let (root, manifest) = mine(apps, id).ok_or(none)?;
    let name = manifest.name;
    stop(id);
    made::gone(&root).map_err(|why| format!("{name} could not be removed: {why}."))?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::tests::folders;
    use std::cell::RefCell;

    fn entry(name: &str, command: &[&str], icon: &str) -> programs::Program {
        programs::Program {
            id: format!("{}.desktop", name.to_lowercase()),
            name: name.to_owned(),
            about: String::new(),
            command: command.iter().map(|word| (*word).to_owned()).collect(),
            icon: icon.to_owned(),
            file: PathBuf::new(),
        }
    }

    #[test]
    fn a_command_is_named_after_the_program_it_starts() {
        let all = [
            entry("Neovim", &["nvim", "%F"], "no-such-picture-anywhere"),
            entry("btop++", &["/usr/bin/btop"], "no-such-picture-anywhere"),
        ];
        let named = |command: &str| {
            let found = look_among(command, &all);
            (found.name, found.program)
        };
        assert_eq!(
            named("nvim ~/notes.md"),
            ("Neovim".into(), Some("nvim".into()))
        );
        assert_eq!(named("btop"), ("btop++".into(), Some("btop".into())));
        assert_eq!(
            named("LANG=C sudo /usr/bin/htop -d 5"),
            ("Htop".into(), Some("htop".into()))
        );
        assert_eq!(named("(a; b)"), ("Command".into(), None));
        assert_eq!(look_among("btop", &all).command, "btop");
        assert!(look_among("nvim", &all).picture.is_none());
        assert_eq!(capital("élan"), "Élan");
        assert!(asks("btop").starts_with("command -v btop >/dev/null 2>&1 && echo "));
        assert_eq!(answered("hello from my settings\nclbr-found\n"), Some(true));
        assert_eq!(answered("clbr-lost\r\n"), Some(false));
        assert_eq!(answered("it says clbr-lost somewhere"), None);
        assert_eq!(answered(""), None);
    }

    /// A look at a command no computer has a picture for.
    fn found(command: &str) -> Looked {
        look_among(command, &[])
    }

    #[test]
    fn an_app_is_written_listed_and_taken_away() {
        let (dir, apps) = folders("commands");
        let id = add(&apps, " Tasks ", &found("zzqq --utf-force")).unwrap();
        assert_eq!(id, "cmd-tasks");
        let root = apps.theirs().unwrap().join(&id);
        let manifest = access::manifest(&root);
        assert_eq!(manifest.name, "Tasks");
        assert_eq!(manifest.command.as_deref(), Some("zzqq --utf-force"));
        assert_eq!(manifest.about, "zzqq --utf-force");
        assert!(manifest.access.is_empty());
        assert_eq!(manifest.icon, Some(access::Icon::Named(PLAIN.into())));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(made(&apps, &id) && !made(&apps, "system") && !made(&apps, "none"));
        let listed = list(&apps);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["app"], "cmd-tasks");
        assert_eq!(listed[0]["command"], "zzqq --utf-force");
        assert_eq!(listed[0]["glyph"], PLAIN);
        // No second app takes the name, whatever it runs.
        let again = add(&apps, "tasks", &found("zzqh")).unwrap_err();
        assert!(again.contains("already have an app called"), "{again}");
        assert!(add(&apps, "System", &found("zzqh")).is_err());
        assert!(add(&apps, "  ", &found("zzqh")).is_err());
        // A name no folder can carry is filed under the program.
        assert_eq!(add(&apps, "Задачи", &found("zzqh")).unwrap(), "cmd-zzqh");
        assert_eq!(add(&apps, "任务", &found("(a; b)")).unwrap(), "cmd-command");
        let stopped = RefCell::new(Vec::new());
        let stop = |id: &str| stopped.borrow_mut().push(id.to_owned());
        assert_eq!(take(&apps, &id, &stop).unwrap(), "Tasks");
        assert_eq!(*stopped.borrow(), ["cmd-tasks"]);
        assert!(!root.exists() && !made(&apps, &id));
        assert_eq!(list(&apps).as_array().unwrap().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_persons_command_is_removed() {
        let (dir, apps) = folders("commands-only");
        let theirs = apps.theirs().unwrap().to_owned();
        // An installed app, and a website the person made.
        fs::create_dir_all(theirs.join("tides")).unwrap();
        fs::write(theirs.join("tides/app.json"), r#"{"name":"Tides"}"#).unwrap();
        fs::write(theirs.join("tides/index.html"), "").unwrap();
        fs::create_dir_all(theirs.join("site-mail")).unwrap();
        let site = r#"{"name":"Mail","site":"https://example.com/"}"#;
        fs::write(theirs.join("site-mail/app.json"), site).unwrap();
        let never = |_: &str| panic!("nothing is stopped");
        for not in ["tides", "site-mail", "system", "cmd-none", "..", ""] {
            assert!(take(&apps, not, &never).is_err(), "{not}");
        }
        assert!(theirs.join("tides").exists() && theirs.join("site-mail").exists());
        assert!(list(&apps).as_array().unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
