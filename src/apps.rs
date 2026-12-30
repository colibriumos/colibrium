//! Where apps are. The desktop's own are in one folder, which only the
//! administrator writes. The ones the person installs are in a folder of
//! the person's. An app is named by its folder, and the desktop's own come
//! first: nothing installed later takes the name of one of them, and with
//! the name its answers and its place.
use crate::{app, place};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The folder of apps, in what comes with the desktop and in what the
/// person installs.
pub const FOLDER: &str = "apps";

#[derive(Clone, Debug, PartialEq)]
pub struct Apps {
    ours: PathBuf,
    theirs: Option<PathBuf>,
}

impl Apps {
    pub fn new(ours: PathBuf, theirs: Option<PathBuf>) -> Apps {
        Apps { ours, theirs }
    }

    /// The desktop's apps in this folder, and the person's where the
    /// session says their folders are.
    pub fn beside(ours: &Path) -> Apps {
        Apps::new(ours.to_owned(), place::data(FOLDER))
    }

    /// Every app, for one app that runs from the folder `root`. An app the
    /// person installed lies in their folder, and the desktop's own are
    /// then where the desktop is installed.
    pub fn around(root: &Path) -> Apps {
        let beside = root.parent().unwrap_or(root);
        let theirs = place::data(FOLDER);
        let same = |folder: &PathBuf| folder.canonicalize().ok() == beside.canonicalize().ok();
        match (theirs.as_ref().is_some_and(same), place::shared(FOLDER)) {
            (true, Some(ours)) => Apps::new(ours, theirs),
            _ => Apps::new(beside.to_owned(), theirs),
        }
    }

    /// The folder the person's apps are installed in, if the session says
    /// where their folders are.
    pub fn theirs(&self) -> Option<&Path> {
        self.theirs.as_deref()
    }

    /// Whether the desktop itself has an app by this name.
    pub fn ours(&self, id: &str) -> bool {
        app::valid(id) && self.ours.join(id).is_dir()
    }

    /// The folder of the app by this name, if there is one.
    pub fn root(&self, id: &str) -> Option<PathBuf> {
        if !app::valid(id) {
            return None;
        }
        let held = |folder: &Path| Some(folder.join(id)).filter(|root| root.is_dir());
        held(&self.ours).or_else(|| held(self.theirs.as_deref()?))
    }

    /// The folder of every app, in the order of their names.
    pub fn roots(&self) -> Vec<PathBuf> {
        let named = |folder: &Path| -> Vec<(String, PathBuf)> {
            let entries = fs::read_dir(folder).into_iter().flatten().flatten();
            let roots = entries
                .map(|entry| entry.path())
                .filter(|root| root.is_dir());
            roots
                .filter_map(|root| Some((app::id(&root)?, root)))
                .collect()
        };
        let mut all = named(&self.ours);
        if let Some(theirs) = &self.theirs {
            let installed: Vec<_> = named(theirs)
                .into_iter()
                .filter(|(id, _)| !all.iter().any(|(ours, _)| ours == id))
                .collect();
            all.extend(installed);
        }
        all.sort();
        all.into_iter().map(|(_, root)| root).collect()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::env;

    /// The folder of apps the tests read as ones a person installed.
    pub fn installed() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/installed")
    }

    /// The desktop's own apps as they are in the tree, with those.
    pub fn tree() -> Apps {
        let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps");
        Apps::new(ours, Some(installed()))
    }

    fn folders(name: &str) -> (PathBuf, PathBuf) {
        let dir = env::temp_dir().join(format!("clbr-apps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (ours, theirs) = (dir.join("ours"), dir.join("theirs"));
        fs::create_dir_all(&ours).unwrap();
        fs::create_dir_all(&theirs).unwrap();
        (ours, theirs)
    }

    #[test]
    fn the_desktops_own_app_comes_before_one_installed_under_its_name() {
        let (ours, theirs) = folders("first");
        for root in [
            ours.join("system"),
            theirs.join("system"),
            theirs.join("a-b"),
        ] {
            fs::create_dir_all(root).unwrap();
        }
        let apps = Apps::new(ours.clone(), Some(theirs.clone()));
        assert_eq!(apps.root("system"), Some(ours.join("system")));
        assert_eq!(apps.root("a-b"), Some(theirs.join("a-b")));
        assert_eq!(apps.roots(), [theirs.join("a-b"), ours.join("system")]);
        assert!(apps.ours("system") && !apps.ours("a-b"));
        fs::remove_dir_all(ours.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_name_that_is_no_apps_name_finds_nothing() {
        let (ours, theirs) = folders("names");
        fs::create_dir_all(theirs.join("Mixed")).unwrap();
        fs::write(theirs.join("a-file"), "").unwrap();
        let apps = Apps::new(ours.clone(), Some(theirs));
        for name in ["", "..", "../ours", "Mixed", "a-file", "a/b", "none"] {
            assert_eq!(apps.root(name), None, "{name}");
        }
        assert_eq!(apps.roots(), Vec::<PathBuf>::new());
        fs::remove_dir_all(ours.parent().unwrap()).unwrap();
    }

    #[test]
    fn with_no_folder_of_the_persons_there_are_the_desktops_own() {
        let (ours, _) = folders("alone");
        fs::create_dir_all(ours.join("bar")).unwrap();
        let apps = Apps::new(ours.clone(), None);
        assert_eq!(apps.roots(), [ours.join("bar")]);
        assert_eq!(apps.theirs(), None);
        fs::remove_dir_all(ours.parent().unwrap()).unwrap();
    }
}
