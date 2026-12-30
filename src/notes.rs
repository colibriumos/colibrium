//! Session notifications outlive their banners. The host of
//! the app that sends one writes it here, and the host of the app that shows
//! them reads here. Pages pass nothing to each other.
use serde_json::{Value, json};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// The most kept at once, and the most kept from one sender. A sender past
/// its share loses its own oldest, so no app can push the others out.
pub const KEPT: usize = 50;
pub const EACH: usize = 5;

/// How long a title and a body may be, in characters.
const TITLE: usize = 80;
const BODY: usize = 400;

/// Where this user's notifications are kept while they are signed in.
pub fn dir() -> Option<PathBuf> {
    crate::place::run("notifications")
}

/// Makes the folder if it is not there. Only this user can look inside.
pub fn ready(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// An id is digits and dashes, so it is safe as a file name.
fn known(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// Text as the desktop keeps it: trimmed, cut to length, and on one line
/// unless `lines` is set.
fn plain(text: &str, most: usize, lines: bool) -> String {
    let kept = |c: char| match c {
        '\n' if lines => '\n',
        c if c.is_control() => ' ',
        c => c,
    };
    text.trim().chars().map(kept).take(most).collect()
}

// A timeout in the corner and a click in the drawer can arrive together.
// Serialize updates across hosts. Readers see whole files by atomic rename.
fn lock(dir: &Path) -> io::Result<fs::File> {
    let held = fs::File::open(dir)?;
    held.lock()?;
    Ok(held)
}

fn write(dir: &Path, id: &str, note: &Value) -> io::Result<()> {
    let draft = dir.join(format!(".{id}"));
    fs::write(&draft, note.to_string())?;
    fs::rename(draft, dir.join(format!("{id}.json")))
}

/// Everything kept, oldest first, each with its id.
fn kept(dir: &Path) -> Vec<(String, Value)> {
    let mut notes: Vec<(String, Value)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json").filter(|id| known(id))?;
            let note = serde_json::from_str(&fs::read_to_string(entry.path()).ok()?).ok()?;
            Some((id.to_owned(), note))
        })
        .collect();
    // An id starts with when it was made, so ids sort by age.
    notes.sort_by(|a, b| a.0.cmp(&b.0));
    notes
}

/// Keeps a notification from `app`, shown to the person as `name`. An app
/// outside the desktop has no `app`. Returns the notification's id.
pub fn post(
    dir: &Path,
    app: Option<&str>,
    name: &str,
    title: &str,
    body: &str,
) -> io::Result<String> {
    keep(dir, app, name, title, body, false)
}

/// Keeps a notification that stays in front of the person until it is taken
/// away, for something that is still going on. Only the desktop's own parts
/// make one: no app and no program outside the desktop is given a way to.
pub fn pin(
    dir: &Path,
    app: Option<&str>,
    name: &str,
    title: &str,
    body: &str,
) -> io::Result<String> {
    keep(dir, app, name, title, body, true)
}

fn keep(
    dir: &Path,
    app: Option<&str>,
    name: &str,
    title: &str,
    body: &str,
    stays: bool,
) -> io::Result<String> {
    let title = plain(title, TITLE, false);
    if title.is_empty() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    ready(dir)?;
    let _held = lock(dir)?;
    let name = plain(name, TITLE, false);
    let notes = kept(dir);
    let same = |note: &&(String, Value)| note.1["app"] == json!(app) && note.1["name"] == name;
    let mine: Vec<&(String, Value)> = notes.iter().filter(same).collect();
    let over = (mine.len() + 1).saturating_sub(EACH);
    for (id, _) in mine.iter().take(over) {
        remove(dir, id)?;
    }
    let notes = kept(dir);
    for (id, _) in notes.iter().take((notes.len() + 1).saturating_sub(KEPT)) {
        remove(dir, id)?;
    }
    static MADE: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = now.map_or(0, |now| now.as_millis() as u64);
    let (pid, made) = (std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
    let id = format!("{time:013}-{pid}-{made:06}");
    let mut note = json!({
        "app": app,
        "name": name,
        "title": title,
        "body": plain(body, BODY, true),
        "time": time,
    });
    if stays {
        note["stays"] = true.into();
    }
    write(dir, &id, &note)?;
    Ok(id)
}

/// Only banners that still need to be shown, newest first.
pub fn list(dir: &Path) -> Value {
    entries(dir, false)
}

/// Recent notifications, including banners that have timed out.
pub fn history(dir: &Path) -> Value {
    entries(dir, true)
}

/// Banners that timed out still count until read or cleared.
pub(crate) fn unread(dir: &Path) -> usize {
    kept(dir)
        .iter()
        .filter(|(_, item)| item.is_object() && item["read"] != true)
        .count()
}

fn entries(dir: &Path, history: bool) -> Value {
    kept(dir)
        .into_iter()
        .rev()
        .filter_map(|(id, mut note)| {
            let object = note.as_object_mut()?;
            let quiet = object.remove("quiet") == Some(Value::Bool(true));
            if history {
                object.entry("read").or_insert(false.into());
            } else if quiet {
                return None;
            } else {
                object.remove("read");
            }
            object.insert("id".into(), id.into());
            Some(note)
        })
        .collect()
}

fn remove(dir: &Path, id: &str) -> io::Result<()> {
    fs::remove_file(dir.join(format!("{id}.json")))
}

/// A sender withdrawing a notice, or a person dismissing one, removes it.
pub fn dismiss(dir: &Path, id: &str) -> bool {
    let Ok(_held) = lock(dir) else { return false };
    known(id) && remove(dir, id).is_ok()
}

#[derive(Clone, Copy)]
pub enum Change {
    Expire,
    Read,
    Unread,
    Clear,
}

/// Apply only to ids the caller saw, even if more arrive before a bulk
/// action. Expiry never undoes a read. Marking unread cannot replay a toast.
pub fn change(dir: &Path, ids: &[&str], change: Change) -> io::Result<()> {
    if ids.len() > KEPT || !ids.iter().all(|id| known(id)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let _held = lock(dir)?;
    for id in ids {
        let mut note: Value = match fs::read(dir.join(format!("{id}.json"))) {
            Ok(data) => serde_json::from_slice(&data)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if matches!(change, Change::Clear) {
            remove(dir, id)?;
            continue;
        }
        if !note.is_object() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if !matches!(change, Change::Expire) {
            note["read"] = matches!(change, Change::Read).into();
        }
        if note["stays"] != true && !matches!(change, Change::Unread) {
            note["quiet"] = true.into();
        }
        write(dir, id, &note)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn dir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("clbr-notes-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn keeps_what_apps_send_newest_first_until_dismissed() {
        let dir = dir("keeps");
        let first = post(&dir, Some("weather"), "Weather", "Rain soon", "In an hour.").unwrap();
        let second = post(&dir, None, "Mail", "  Two new\nmessages ", "").unwrap();
        let notes = list(&dir);
        assert_eq!(notes[0]["id"], json!(second));
        assert_eq!(notes[0]["app"], Value::Null);
        assert_eq!(notes[0]["title"], json!("Two new messages"));
        assert_eq!(notes[1]["name"], json!("Weather"));
        assert_eq!(notes[1]["body"], json!("In an hour."));
        assert!(dismiss(&dir, &first));
        assert!(!dismiss(&dir, &first));
        assert_eq!(list(&dir).as_array().unwrap().len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn expiry_keeps_unread_history_without_replaying_a_banner() {
        let dir = dir("expiry");
        let id = post(&dir, None, "App", "New mail", "").unwrap();
        let ids = [id.as_str()];
        assert_eq!(unread(&dir), 1);
        change(&dir, &ids, Change::Expire).unwrap();
        assert_eq!(unread(&dir), 1);
        assert_eq!(list(&dir), json!([]));
        assert_eq!(history(&dir)[0]["read"], false);
        change(&dir, &ids, Change::Read).unwrap();
        change(&dir, &ids, Change::Expire).unwrap();
        assert_eq!(history(&dir)[0]["read"], true);
        assert_eq!(unread(&dir), 0);
        change(&dir, &ids, Change::Unread).unwrap();
        assert_eq!(unread(&dir), 1);
        assert_eq!(history(&dir)[0]["read"], false);
        assert_eq!(list(&dir), json!([]));
        assert!(dismiss(&dir, &id));
        change(&dir, &ids, Change::Read).unwrap();
        assert_eq!(history(&dir), json!([]));
        assert_eq!(unread(&dir), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bulk_changes_only_affect_the_snapshot_and_leave_pinned_banners_visible_on_read() {
        let dir = dir("bulk");
        let a = pin(&dir, None, "App", "Pinned", "").unwrap();
        let b = post(&dir, None, "App", "Earlier", "").unwrap();
        let ids = [a.as_str(), b.as_str()];
        let c = post(&dir, None, "App", "Later", "").unwrap();
        assert!(change(&dir, &[&a, "../1"], Change::Clear).is_err());
        assert!(change(&dir, &[a.as_str(); KEPT + 1], Change::Clear).is_err());
        change(&dir, &ids, Change::Read).unwrap();
        assert_eq!(list(&dir)[1]["id"], a);
        assert_eq!(list(&dir).as_array().unwrap().len(), 2);
        assert_eq!(history(&dir)[0]["read"], false);
        change(&dir, &ids, Change::Clear).unwrap();
        change(&dir, &ids, Change::Expire).unwrap();
        assert_eq!(history(&dir).as_array().unwrap().len(), 1);
        assert_eq!(history(&dir)[0]["id"], c);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn refuses_an_empty_title_and_cuts_long_text() {
        let dir = dir("cuts");
        assert!(post(&dir, Some("a"), "A", " \n ", "body").is_err());
        post(&dir, Some("a"), "A", &"t".repeat(500), &"b".repeat(5000)).unwrap();
        let notes = list(&dir);
        assert_eq!(notes[0]["title"].as_str().unwrap().len(), TITLE);
        assert_eq!(notes[0]["body"].as_str().unwrap().len(), BODY);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_sender_cannot_push_the_others_out() {
        let dir = dir("share");
        post(&dir, Some("quiet"), "Quiet", "Once", "").unwrap();
        for count in 0..KEPT + 10 {
            post(&dir, Some("loud"), "Loud", &format!("Again {count}"), "").unwrap();
        }
        let notes = list(&dir);
        let notes = notes.as_array().unwrap();
        assert_eq!(notes.len(), EACH + 1);
        assert_eq!(notes[0]["title"], json!(format!("Again {}", KEPT + 9)));
        assert_eq!(notes[EACH]["name"], json!("Quiet"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keeps_no_more_than_its_limit() {
        let dir = dir("limit");
        for count in 0..KEPT + 3 {
            post(&dir, Some(&format!("app{count}")), "App", "Hello", "").unwrap();
        }
        let notes = list(&dir);
        let notes = notes.as_array().unwrap();
        assert_eq!(notes.len(), KEPT);
        assert_eq!(notes[KEPT - 1]["app"], json!("app3"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_id_never_leads_out_of_the_folder() {
        let dir = dir("ids");
        post(&dir, Some("a"), "A", "Hello", "").unwrap();
        fs::write(dir.join("stray.json"), "{}").unwrap();
        for id in ["../stray", "stray", "", "1/2", ".."] {
            assert!(!dismiss(&dir, id), "{id}");
        }
        assert_eq!(list(&dir).as_array().unwrap().len(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_pinned_notification_says_that_it_stays() {
        let dir = dir("pin");
        let stays = pin(&dir, None, "Colibrium", "Steam is still starting", "").unwrap();
        let goes = post(&dir, None, "Colibrium", "Steam did not start", "").unwrap();
        let listed = list(&dir);
        let of = |id: &str| {
            listed
                .as_array()
                .unwrap()
                .iter()
                .find(|note| note["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(of(&stays)["stays"], true);
        assert!(of(&goes).get("stays").is_none());
        assert!(dismiss(&dir, &stays));
        fs::remove_dir_all(dir).unwrap();
    }
}
