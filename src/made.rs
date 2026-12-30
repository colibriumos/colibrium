//! What the apps a person makes for themselves have in common: a website
//! ([`crate::sites`]) and a command ([`crate::commands`]) made an app.
//! Each is a folder among the person's apps that holds a manifest and a
//! picture and no page. The desktop's own windows write and remove them.
use crate::{access, app, apps::Apps, install, items};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

/// How long such an app's name may be, in characters: as long as the name
/// of an app a person installs.
pub const CALLED: usize = 40;

/// A name as an app may carry it: one line, no longer than [`CALLED`].
pub fn called(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let name = words.join(" ");
    let name: String = name.chars().filter(|c| !c.is_control()).collect();
    let name: String = name.trim().chars().take(CALLED).collect();
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Words as a folder may be named: small letters and digits, with a dash
/// where anything else stood.
pub(crate) fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.chars().map(|c| c.to_ascii_lowercase()) {
        match c.is_ascii_lowercase() || c.is_ascii_digit() {
            true => slug.push(c),
            false if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            false => {}
        }
    }
    let short: String = slug.chars().take(30).collect();
    short.trim_end_matches('-').to_owned()
}

/// A folder name nothing has: no app, the desktop's or the person's, and
/// nothing `left` behind by an app that was there before. It begins with
/// `start`, which keeps one kind of made app apart from the other and from
/// what is installed later, and is named after the first of `after` that a
/// folder's name can carry.
pub(crate) fn id(
    apps: &Apps,
    start: &str,
    after: &[&str],
    left: &dyn Fn(&str) -> bool,
) -> Option<String> {
    let theirs = apps.theirs()?;
    let mut named = after.iter().map(|text| slug(text));
    let named = named.find(|slug| !slug.is_empty())?;
    let free = |id: &String| {
        app::valid(id)
            && apps.root(id).is_none()
            && theirs.join(id).symlink_metadata().is_err()
            && !left(id)
    };
    let mut tried = (1..100).map(|turn| match turn {
        1 => format!("{start}{named}"),
        turn => format!("{start}{named}-{turn}"),
    });
    tried.find(free)
}

/// Why an app may not be called this, if an app already is. Two apps of
/// one name cannot be told apart in the launcher, and nothing a person
/// makes passes for one of the desktop's own apps.
pub(crate) fn taken(apps: &Apps, name: &str) -> Option<String> {
    let same = |(_, manifest): &(String, access::Manifest)| {
        manifest.name.to_lowercase() == name.to_lowercase()
    };
    let taken = access::installed(apps).iter().any(same);
    taken.then(|| format!("You already have an app called {name}. Give this one another name."))
}

/// Writes the app's folder: its manifest, and its picture under the file
/// name given with it. The folder appears whole or not at all.
pub(crate) fn lay(
    apps: &Apps,
    id: &str,
    manifest: &Value,
    picture: Option<(&str, &[u8])>,
) -> Result<(), String> {
    let lost = "The desktop could not find the folder your apps are kept in.";
    let theirs = apps.theirs().ok_or(lost)?;
    let cannot = |why: io::Error| format!("The app could not be written: {why}.");
    fs::create_dir_all(theirs).map_err(cannot)?;
    // A name no app may have, so nothing lists the folder until it is whole.
    let draft = theirs.join(format!(".{id}.{}", std::process::id()));
    let _ = fs::remove_dir_all(&draft);
    let written = fs::create_dir(&draft)
        .and_then(|()| fs::write(draft.join("app.json"), format!("{manifest:#}\n")))
        .and_then(|()| picture.map_or(Ok(()), |(file, data)| fs::write(draft.join(file), data)))
        .and_then(|()| fs::rename(&draft, theirs.join(id)));
    written.map_err(|why| {
        let _ = fs::remove_dir_all(&draft);
        cannot(why)
    })
}

/// The folder of the person's app by this name, with what its manifest
/// says. Never one of the desktop's own, or a folder that leads elsewhere.
pub(crate) fn folder(apps: &Apps, id: &str) -> Option<(PathBuf, access::Manifest)> {
    if !app::valid(id) || apps.ours(id) {
        return None;
    }
    let root = apps.theirs()?.join(id);
    if root.is_symlink() || !root.is_dir() {
        return None;
    }
    let manifest = access::manifest(&root);
    Some((root, manifest))
}

/// What the list of apps says of one, for the window that lists the made
/// ones: hand it to `<clbr-mark>` for the picture.
pub(crate) fn brief(id: &str, root: &Path, manifest: &access::Manifest) -> Value {
    let glyph = match &manifest.icon {
        Some(access::Icon::Named(name)) => Some(name.as_str()),
        _ => None,
    };
    let own = items::own(root, manifest.icon.as_ref()).is_some();
    json!({ "app": id, "name": manifest.name, "glyph": glyph, "icon": own })
}

/// The services this app runs in now, as the desktop named them.
fn running(id: &str) -> Vec<String> {
    let listed = Command::new("systemctl")
        .args(["--user", "list-units", "--plain", "--no-legend", "--all"])
        .arg(format!("clbr-app-{id}-*.service"))
        .output();
    let listed = listed.map(|listed| String::from_utf8_lossy(&listed.stdout).into_owned());
    let listed = listed.unwrap_or_default();
    let units = listed
        .lines()
        .filter_map(|line| line.split_whitespace().next());
    let ours = units.filter(|unit| install::runs(id, unit));
    ours.map(str::to_owned).collect()
}

/// Closes the app if it is open.
pub(crate) fn stop(id: &str) {
    for unit in running(id) {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", &unit])
            .status();
    }
}

/// Removes a folder and what is in it. One that is not there is gone already.
pub(crate) fn gone(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => Err(why),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::env;

    /// A folder of the desktop's apps with System in it, and an empty one
    /// of the person's.
    pub(crate) fn folders(name: &str) -> (PathBuf, Apps) {
        let dir = env::temp_dir().join(format!("clbr-made-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (ours, theirs) = (dir.join("ours"), dir.join("theirs"));
        fs::create_dir_all(ours.join("system")).unwrap();
        fs::write(ours.join("system/app.json"), r#"{"name":"System"}"#).unwrap();
        fs::write(ours.join("system/index.html"), "").unwrap();
        (dir, Apps::new(ours, Some(theirs)))
    }

    #[test]
    fn a_name_is_one_short_line() {
        assert_eq!(called("  My \n  Mail\t"), Some("My Mail".into()));
        assert_eq!(called(" \u{7} "), None);
        assert_eq!(called(""), None);
        let long = called(&"a".repeat(100)).unwrap();
        assert_eq!(long.chars().count(), CALLED);
    }

    #[test]
    fn a_folder_is_named_after_the_app_and_takes_no_name_in_use() {
        let (dir, apps) = folders("id");
        let none = |_: &str| false;
        let named = |name: &str| id(&apps, "site-", &[name, "mail.example.com"], &none);
        assert_eq!(named("My Mail!"), Some("site-my-mail".into()));
        // A name with no letter a folder can carry is named after what comes next.
        assert_eq!(named("Почта"), Some("site-mail-example-com".into()));
        assert_eq!(id(&apps, "site-", &["Почта", "…"], &none), None);
        assert_eq!(slug("--A  b--"), "a-b");
        fs::create_dir_all(apps.theirs().unwrap().join("site-my-mail")).unwrap();
        assert_eq!(named("My Mail"), Some("site-my-mail-2".into()));
        // What an earlier app left is not handed to a new one.
        let left = |id: &str| id == "site-my-mail-2";
        let after = id(&apps, "site-", &["My Mail"], &left);
        assert_eq!(after, Some("site-my-mail-3".into()));
        // The other kind of made app has names of its own.
        assert_eq!(
            id(&apps, "cmd-", &["My Mail"], &none),
            Some("cmd-my-mail".into())
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_app_takes_a_name_in_use() {
        let (dir, apps) = folders("taken");
        assert!(taken(&apps, "system").is_some() && taken(&apps, "System").is_some());
        assert_eq!(taken(&apps, "Systems"), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_folder_is_written_whole_and_only_the_persons_is_found() {
        let (dir, apps) = folders("lay");
        let manifest = json!({ "name": "One", "icon": "icon.png" });
        lay(&apps, "cmd-one", &manifest, Some(("icon.png", b"picture"))).unwrap();
        let theirs = apps.theirs().unwrap().to_owned();
        assert_eq!(
            fs::read(theirs.join("cmd-one/icon.png")).unwrap(),
            b"picture"
        );
        assert_eq!(fs::read_dir(&theirs).unwrap().count(), 1);
        let (root, read) = folder(&apps, "cmd-one").unwrap();
        assert_eq!((root, read.name.as_str()), (theirs.join("cmd-one"), "One"));
        std::os::unix::fs::symlink(theirs.join("cmd-one"), theirs.join("cmd-link")).unwrap();
        for not in ["system", "cmd-link", "cmd-none", "..", "", "Cmd-One"] {
            assert!(folder(&apps, not).is_none(), "{not}");
        }
        assert!(gone(&theirs.join("cmd-one")).is_ok() && gone(&theirs.join("cmd-one")).is_ok());
        fs::remove_dir_all(dir).unwrap();
    }
}
