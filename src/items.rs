//! What apps put in the bar. An item is data: a section, an icon, a short
//! text and the page a click opens. The bar draws it, so no code of the app
//! runs in the bar. An app changes its own text through its host, which
//! keeps it here for the host of the bar to read.
use crate::{
    access::{self, State, Store},
    app,
    apps::Apps,
    notes,
};
use gtk::glib;
use serde_json::{Value, json};
use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// How long an item's text may be, in characters.
const TEXT: usize = 16;
/// How large an icon file may be.
pub(crate) const ICON: u64 = 32 * 1024;

/// Where the texts apps have set are kept while this user is signed in.
pub fn dir() -> Option<PathBuf> {
    crate::place::run("bar")
}

/// Makes the folder if it is not there. Only this user can look inside.
pub fn ready(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// Text as the bar shows it: one short line.
fn plain(text: &str) -> String {
    let spaced = |c: char| if c.is_control() { ' ' } else { c };
    text.trim().chars().map(spaced).take(TEXT).collect()
}

/// Keeps the text `app` wants on its item. An empty text goes back to the
/// one in its manifest.
pub fn set(dir: &Path, app: &str, text: &str) -> io::Result<()> {
    if !app::valid(app) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    ready(dir)?;
    let draft = dir.join(format!(".{app}.{}", std::process::id()));
    fs::write(&draft, plain(text))?;
    fs::rename(draft, dir.join(app))?;
    // The item is fresh again, so the person is told if it next falls behind.
    let _ = fs::remove_file(told(dir, app));
    Ok(())
}

/// Marks that the person has been told an app's item is out of date.
fn told(dir: &Path, app: &str) -> PathBuf {
    dir.join(format!(".told-{app}"))
}

/// Tells the person, with a notification under the app's name, that its
/// item could not be refreshed and why. It says so once, until the item is
/// next set. False if they had already been told.
pub fn stuck(dir: &Path, notes: &Path, app: &str, name: &str, why: &str) -> bool {
    if !app::valid(app) || told(dir, app).exists() || ready(dir).is_err() {
        return false;
    }
    let title = format!("{name}'s item in the bar is out of date");
    fs::write(told(dir, app), "").is_ok()
        && notes::post(notes, Some(app), name, &title, why).is_ok()
}

/// The text `app` last set, if it set one.
fn text(dir: &Path, app: &str) -> Option<String> {
    let text = fs::read_to_string(dir.join(app)).ok()?;
    Some(plain(&text)).filter(|text| !text.is_empty())
}

/// The file of a picture an app names, and its kind. Only a small SVG or
/// PNG from inside the app's folder is taken.
pub fn file(root: &Path, file: &str) -> Option<(PathBuf, &'static str)> {
    let path = app::resolve(root, file)?;
    let kind = match app::content_type(&path) {
        kind @ ("image/svg+xml" | "image/png") => kind,
        _ => return None,
    };
    let small = fs::metadata(&path).is_ok_and(|about| about.len() <= ICON);
    small.then_some((path, kind))
}

/// The file of the picture an app's manifest names as its own, if there is
/// one in the app's folder. An icon of the desktop's is not a file of the app's.
pub fn own(root: &Path, icon: Option<&access::Icon>) -> Option<(PathBuf, &'static str)> {
    let access::Icon::Own(name) = icon? else {
        return None;
    };
    file(&root.canonicalize().ok()?, name)
}

/// An app's icon as an address a page can show without reaching the app's
/// files.
pub(crate) fn icon(root: &Path, name: &str) -> Option<String> {
    // A named desktop symbol follows the bar's foreground colour. App
    // images and program icons keep their own colours.
    if crate::icons::known(name) {
        return Some(format!("/icons/{name}.svg"));
    }
    let (path, kind) = file(root, name)?;
    let data = fs::read(&path).ok()?;
    Some(format!("data:{kind};base64,{}", glib::base64_encode(&data)))
}

/// The bar and the popup host must agree, including on the first press.
/// Only items shipped with the desktop may appear by default. An explicit
/// refusal always wins, and an installed app always needs a grant.
pub fn permitted(store: &Store, apps: &Apps, name: &str) -> bool {
    match store.state(name, access::ITEM) {
        State::Allowed => true,
        State::Ask => access::STANDING.contains(&name) && apps.ours(name),
        State::Denied => false,
    }
}

/// Every item the person can see, by folder name.
pub fn allowed(store: &Store, apps: &Apps) -> Vec<(String, access::Manifest)> {
    access::installed(apps)
        .into_iter()
        .filter(|(app, manifest)| manifest.item.is_some() && permitted(store, apps, app))
        .collect()
}

/// A program running in the background, as an item names it: the start,
/// the program's file name if it is still installed, and what it is called.
pub type Background = (String, Option<String>, String);

/// What the bar draws: [{ app, key, name, section, icon, text, opens, menu }].
/// An item an app asks for once for each program is drawn for each of
/// `background`, with the program's name and the address of its picture,
/// if the person lets that app see which programs are running. `opens`
/// says whether a click does anything, and `menu` whether the item has one.
pub fn list(store: &Store, apps: &Apps, dir: &Path, background: &[Background]) -> Value {
    let drawn = |(app, manifest): (String, access::Manifest)| {
        let item = manifest.item?;
        let root = apps.root(&app)?.canonicalize().ok()?;
        let own = item.icon.as_ref().and_then(|file| icon(&root, file));
        let opens = item.opens.is_some() || manifest.surface == access::Surface::Drawer;
        let menu = item.menu.is_some();
        if !item.each {
            return Some(vec![json!({
                "app": app,
                "key": app,
                "name": manifest.name,
                "section": item.section,
                "icon": own,
                "text": text(dir, &app).unwrap_or(item.text),
                "opens": opens,
                "menu": menu,
            })]);
        }
        if store.state(&app, access::RUNNING) != State::Allowed {
            return None;
        }
        let one = |(start, program, name): &Background| {
            let picture = program
                .as_ref()
                .map(|program| format!("/desktop/apps/icon/{program}"));
            json!({
                "app": app,
                "key": format!("{app} {start}"),
                "name": name,
                "section": item.section,
                "icon": picture.or_else(|| own.clone()),
                "spare": own,
                "text": "",
                // A program that was removed since it started cannot be opened.
                "opens": program.is_some(),
                "menu": menu,
            })
        };
        Some(background.iter().map(one).collect())
    };
    // Items for programs come first in their section, so that the items
    // that are always there keep their places as programs come and go.
    let mut all = allowed(store, apps);
    all.sort_by_key(|(_, manifest)| !manifest.item.as_ref().is_some_and(|item| item.each));
    all.into_iter().filter_map(drawn).flatten().collect()
}

/// What a press on an item does.
#[derive(Debug, PartialEq)]
pub enum Press {
    /// Toggles the reserved column, independently of any open popup.
    Drawer,
    /// Shows a page of the app in a card under the item: which page,
    /// "opens" or "menu", and the start of the program the item stands
    /// for, or nothing for an app's one item.
    Card(&'static str, String),
    /// Opens the program the item stands for.
    Program(String),
}

/// The app whose item is drawn under `key`, and what a click on it does,
/// or with `menu` a press for its menu. `None` if nothing is drawn under
/// that key now, or if the item has nothing for that press.
pub fn press(
    store: &Store,
    apps: &Apps,
    background: &[Background],
    key: &str,
    menu: bool,
) -> Option<(String, Press)> {
    let (app, start) = match key.split_once(' ') {
        Some((app, start)) => (app, Some(start)),
        None => (key, None),
    };
    let (app, manifest) = allowed(store, apps).into_iter().find(|(id, _)| id == app)?;
    let item = manifest.item?;
    // An item for each program stands for one that is in the background now.
    let stands = match (item.each, start) {
        (false, None) => None,
        (true, Some(start)) if store.state(&app, access::RUNNING) == State::Allowed => {
            Some(background.iter().find(|(each, ..)| each == start)?)
        }
        _ => return None,
    };
    let press = match (menu, stands) {
        (true, _) => {
            item.menu?;
            Press::Card("menu", start.unwrap_or_default().to_owned())
        }
        (false, None) if manifest.surface == access::Surface::Drawer => Press::Drawer,
        (false, None) => {
            item.opens?;
            Press::Card("opens", String::new())
        }
        (false, Some((_, program, _))) => Press::Program(program.clone()?),
    };
    Some((app, press))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    fn dir(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("clbr-items-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Answers for a person who turned off every item that comes with the
    /// desktop, so a test counts only the items it allows itself.
    fn bare(answers: &Path) -> Store {
        let store = Store::new(answers.to_owned());
        for app in access::STANDING {
            store.set(app, access::ITEM, State::Denied).unwrap();
        }
        store
    }

    #[test]
    fn keeps_one_short_line_for_each_app() {
        let dir = dir("text");
        set(&dir, "weather", "  9°\nand a very long tail of words ").unwrap();
        assert_eq!(text(&dir, "weather").as_deref(), Some("9° and a very lo"));
        set(&dir, "weather", "").unwrap();
        assert_eq!(text(&dir, "weather"), None);
        assert!(set(&dir, "../weather", "x").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn says_once_that_an_item_fell_behind_until_it_is_set_again() {
        let (dir, notes) = (dir("stuck"), dir("stuck-notes"));
        assert!(stuck(
            &dir,
            &notes,
            "weather",
            "Weather",
            "It waits for an answer."
        ));
        assert!(!stuck(
            &dir,
            &notes,
            "weather",
            "Weather",
            "It waits for an answer."
        ));
        let kept = notes::list(&notes);
        assert_eq!(kept.as_array().unwrap().len(), 1);
        assert_eq!(
            kept[0]["title"],
            json!("Weather's item in the bar is out of date")
        );
        assert_eq!(kept[0]["app"], json!("weather"));
        set(&dir, "weather", "9°").unwrap();
        assert!(stuck(
            &dir,
            &notes,
            "weather",
            "Weather",
            "It waits for an answer."
        ));
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_dir_all(&notes).unwrap();
    }

    #[test]
    fn an_app_shows_only_a_small_picture_from_its_own_folder() {
        let apps = dir("own");
        let root = apps.join("mine");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("mark.svg"), "<svg/>").unwrap();
        fs::write(root.join("app.js"), "1").unwrap();
        fs::write(root.join("large.png"), vec![0; ICON as usize + 1]).unwrap();
        fs::write(apps.join("other.svg"), "<svg/>").unwrap();
        std::os::unix::fs::symlink(apps.join("other.svg"), root.join("link.svg")).unwrap();
        let own = |name: &str| own(&root, Some(&access::Icon::Own(name.to_owned())));
        let (file, kind) = own("mark.svg").unwrap();
        assert!(file.ends_with("mine/mark.svg") && kind == "image/svg+xml");
        // Not a file that is no picture, one too large, one that is not there,
        // or one outside the folder, by its path or through a link.
        for name in [
            "app.js",
            "large.png",
            "none.svg",
            "../other.svg",
            "link.svg",
        ] {
            assert!(own(name).is_none(), "{name}");
        }
        // An icon of the desktop's is not a file of the app's, and no icon is none.
        let named = access::Icon::Named("wifi".to_owned());
        assert!(super::own(&root, Some(&named)).is_none());
        assert!(super::own(&root, None).is_none());
        fs::remove_dir_all(&apps).unwrap();
    }

    #[test]
    fn the_bar_draws_only_items_the_person_allowed() {
        let apps = crate::apps::tests::tree();
        let (answers, texts) = (dir("answers"), dir("texts"));
        let store = bare(&answers);
        assert_eq!(list(&store, &apps, &texts, &[]), json!([]));
        store.set("weather", access::ITEM, State::Allowed).unwrap();
        set(&texts, "weather", "9°").unwrap();
        let items = list(&store, &apps, &texts, &[]);
        assert_eq!(items.as_array().unwrap().len(), 1);
        assert_eq!(items[0]["app"], json!("weather"));
        assert_eq!(items[0]["text"], json!("9°"));
        assert_eq!(items[0]["section"], json!("right"));
        assert_eq!(items[0]["opens"], json!(true));
        let icon = items[0]["icon"].as_str().unwrap();
        assert!(icon.starts_with("data:image/svg+xml;base64,"));
        store.set("weather", access::ITEM, State::Denied).unwrap();
        assert_eq!(list(&store, &apps, &texts, &[]), json!([]));
        fs::remove_dir_all(&answers).unwrap();
        fs::remove_dir_all(&texts).unwrap();
    }

    #[test]
    fn an_item_that_comes_with_the_desktop_shows_until_it_is_turned_off() {
        let apps = crate::apps::tests::tree();
        let answers = dir("standing-answers");
        let store = Store::new(answers.clone());
        let shown = |store: &Store| -> Vec<String> {
            let apps = allowed(store, &apps);
            apps.into_iter().map(|(app, _)| app).collect()
        };
        // Nothing was answered yet. The desktop's own stand there, and no other app's.
        let first = shown(&store);
        for app in access::STANDING {
            assert!(first.iter().any(|each| each == app), "{app}");
        }
        assert!(!first.iter().any(|each| each == "weather"));
        store.set("power", access::ITEM, State::Denied).unwrap();
        assert!(!shown(&store).iter().any(|each| each == "power"));
        store.set("power", access::ITEM, State::Allowed).unwrap();
        assert!(shown(&store).iter().any(|each| each == "power"));
        fs::remove_dir_all(&answers).unwrap();
    }

    #[test]
    fn each_shipped_popup_has_a_page_and_a_symbol_in_the_bar() {
        let apps = crate::apps::tests::tree();
        let answers = dir("popup-pages");
        let store = Store::new(answers.clone());
        let items = list(&store, &apps, &answers, &[]);
        for name in ["wifi", "display", "power", "bluetooth", "sound", "calendar"] {
            let item = items
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["app"] == name)
                .unwrap();
            assert!(
                item["icon"].as_str().unwrap().starts_with("/icons/"),
                "{name}"
            );
            let root = apps.root(name).unwrap();
            let page = access::manifest(&root).item.unwrap().opens.unwrap();
            assert!(root.join(page).is_file());
            assert!(matches!(
                press(&store, &apps, &[], name, false),
                Some((_, Press::Card("opens", _)))
            ));
        }
    }

    #[test]
    fn drawer_toggles_from_the_bar_without_opening_a_popup() {
        let apps = crate::apps::tests::tree();
        let store = Store::new(dir("drawer-item"));
        let items = list(&store, &apps, store.dir(), &[]);
        assert!(items.as_array().unwrap().iter().any(|item| {
            item["key"] == "drawer" && item["section"] == "right" && item["opens"] == true
        }));
        assert_eq!(
            press(&store, &apps, &[], "drawer", false),
            Some(("drawer".into(), Press::Drawer))
        );
        assert_eq!(press(&store, &apps, &[], "drawer", true), None);
    }

    #[test]
    fn opening_calendar_does_not_grant_control_of_its_bar_item() {
        let apps = crate::apps::tests::tree();
        let store = Store::new(dir("calendar-item"));
        let manifest = access::manifest(&apps.root("calendar").unwrap());
        assert_eq!(manifest.access, [access::ITEM]);
        assert!(permitted(&store, &apps, "calendar"));
        assert!(matches!(
            access::verdict(&store, "calendar", &manifest, access::ITEM),
            access::Verdict::Ask(_)
        ));
    }

    #[test]
    fn a_first_press_on_a_shipped_item_and_revocation() {
        let apps = crate::apps::tests::tree();
        let answers = dir("popup-first-press");
        let store = Store::new(answers.clone());
        let installed = Apps::new(
            answers.join("empty"),
            apps.root("power").unwrap().parent().map(Path::to_owned),
        );
        assert!(!permitted(&store, &apps, "weather"));
        for name in ["power", "calendar", "drawer"] {
            assert!(!permitted(&store, &installed, name));
            let opens = || press(&store, &apps, &[], name, false).is_some();
            assert!(permitted(&store, &apps, name) && opens());
            store.set(name, access::ITEM, State::Denied).unwrap();
            assert!(!permitted(&store, &apps, name) && !opens());
            store.set(name, access::ITEM, State::Allowed).unwrap();
            assert!(permitted(&store, &apps, name) && opens());
            store.set(name, access::ITEM, State::Denied).unwrap();
            assert!(!permitted(&store, &apps, name) && !opens());
        }
        fs::remove_dir_all(answers).unwrap();
    }

    #[test]
    fn an_item_for_each_program_is_drawn_for_each_one_in_the_background() {
        let apps = crate::apps::tests::tree();
        let (answers, texts) = (dir("each-answers"), dir("each-texts"));
        let store = bare(&answers);
        let steam = "clbr-program-steam-1798429293938.service".to_owned();
        let gone = "clbr-program-gone-1798429293939.service".to_owned();
        let background = [
            (
                steam.clone(),
                Some("steam.desktop".to_owned()),
                "Steam".to_owned(),
            ),
            (gone, None, "gone".to_owned()),
        ];
        // In the bar, but not let see which programs run: nothing is drawn.
        store.set("running", access::ITEM, State::Allowed).unwrap();
        assert_eq!(list(&store, &apps, &texts, &background), json!([]));
        store
            .set("running", access::RUNNING, State::Denied)
            .unwrap();
        assert_eq!(list(&store, &apps, &texts, &background), json!([]));
        // Let see them: one item for each, and none when none runs.
        store
            .set("running", access::RUNNING, State::Allowed)
            .unwrap();
        assert_eq!(list(&store, &apps, &texts, &[]), json!([]));
        let items = list(&store, &apps, &texts, &background);
        assert_eq!(items.as_array().unwrap().len(), 2);
        assert_eq!(items[0]["app"], json!("running"));
        assert_eq!(items[0]["key"], json!(format!("running {steam}")));
        assert_eq!(items[0]["name"], json!("Steam"));
        assert_eq!(items[0]["icon"], json!("/desktop/apps/icon/steam.desktop"));
        // A click opens the program, and the other button shows the item's menu.
        assert_eq!(items[0]["opens"], json!(true));
        assert_eq!(items[0]["menu"], json!(true));
        // One that was removed since it started can only be closed, from its menu.
        assert_eq!(items[1]["opens"], json!(false));
        assert_eq!(items[1]["menu"], json!(true));
        // They come before the items that are always there.
        store.set("weather", access::ITEM, State::Allowed).unwrap();
        let with = list(&store, &apps, &texts, &background);
        let apps_of: Vec<&str> = with
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["app"].as_str())
            .collect();
        assert_eq!(apps_of, ["running", "running", "weather"]);
        store.set("weather", access::ITEM, State::Denied).unwrap();
        // A program that is no longer installed has the app's own picture.
        let own = items[1]["icon"].as_str().unwrap();
        assert!(own.starts_with("data:image/svg+xml;base64,"));
        assert_eq!(items[0]["spare"], items[1]["icon"]);
        // Taken out of the bar again: nothing.
        store.set("running", access::ITEM, State::Denied).unwrap();
        assert_eq!(list(&store, &apps, &texts, &background), json!([]));
        fs::remove_dir_all(&answers).unwrap();
        // No text was set, so its folder may never have been made.
        let _ = fs::remove_dir_all(&texts);
    }

    #[test]
    fn a_press_opens_what_the_item_stands_for_and_the_other_button_its_menu() {
        let apps = crate::apps::tests::tree();
        let answers = dir("press-answers");
        let store = Store::new(answers.clone());
        let steam = "clbr-program-steam-1798429293938.service";
        let gone = "clbr-program-gone-1798429293939.service";
        let background = [
            (
                steam.to_owned(),
                Some("steam.desktop".to_owned()),
                "Steam".to_owned(),
            ),
            (gone.to_owned(), None, "gone".to_owned()),
        ];
        let press = |key: &str, menu| press(&store, &apps, &background, key, menu);
        let (item, removed) = (format!("running {steam}"), format!("running {gone}"));
        // Nothing is drawn until the person lets the app into the bar and
        // lets it see what runs, so no press is taken.
        assert_eq!(press(&item, false), None);
        store.set("running", access::ITEM, State::Allowed).unwrap();
        assert_eq!(press(&item, false), None);
        assert_eq!(press(&item, true), None);
        store
            .set("running", access::RUNNING, State::Allowed)
            .unwrap();
        // A click opens the program itself. The other button shows the
        // app's menu page, told which program.
        let running = |press| Some(("running".to_owned(), press));
        assert_eq!(
            press(&item, false),
            running(Press::Program("steam.desktop".to_owned()))
        );
        assert_eq!(
            press(&item, true),
            running(Press::Card("menu", steam.to_owned()))
        );
        // A program that was removed since has only the menu.
        assert_eq!(press(&removed, false), None);
        assert_eq!(
            press(&removed, true),
            running(Press::Card("menu", gone.to_owned()))
        );
        // Only a program in the background now has an item to press.
        for key in [
            "running",
            "running ",
            "running clbr-program-other-1.service",
            "running steam.desktop",
            "nothing clbr-program-steam-1798429293938.service",
        ] {
            assert_eq!(press(key, false), None, "{key}");
            assert_eq!(press(key, true), None, "{key}");
        }
        // An app's one item opens its page, and has no menu unless it names one.
        store.set("weather", access::ITEM, State::Allowed).unwrap();
        let weather = Some(("weather".to_owned(), Press::Card("opens", String::new())));
        assert_eq!(press("weather", false), weather);
        assert_eq!(press("weather", true), None);
        assert_eq!(press(&format!("weather {steam}"), false), None);
        // Turned off again, the items go and so does every press.
        store
            .set("running", access::RUNNING, State::Denied)
            .unwrap();
        assert_eq!(press(&item, false), None);
        assert_eq!(press(&item, true), None);
        fs::remove_dir_all(&answers).unwrap();
    }

    #[test]
    fn takes_an_icon_only_from_inside_the_app() {
        let apps = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        let root = apps.join("sound").canonicalize().unwrap();
        assert!(icon(&root, "icon.svg").is_some());
        assert_eq!(
            icon(&root, "volume-2").as_deref(),
            Some("/icons/volume-2.svg")
        );
        assert_eq!(icon(&root, "invalid-symbol-name"), None);
        assert!(root.join("../gallery/logo.png").is_file());
        assert_eq!(icon(&root, "../gallery/logo.png"), None);
        assert_eq!(icon(&root, "app.js"), None);
        assert_eq!(icon(&root, "/etc/hostname"), None);
    }
}
