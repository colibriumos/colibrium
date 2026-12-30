//! Windowless entry points managed by the existing session host. Each one
//! has its own WebKit web process, network session and ordinary app Desk.
use crate::{
    access::{self, State, Store},
    app::{self, Desk},
    apps::Apps,
    notes, surface,
};
use gtk::{gio, glib, prelude::*};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use webkit6::{WebView, prelude::*};

#[derive(PartialEq)]
struct Entry {
    root: PathBuf,
    script: String,
    // Atomic replacement changes the directory even for an unchanged manifest.
    inode: u64,
    manifest: Vec<u8>,
    grants: Vec<State>,
}

fn permitted(root: &Path, store: &Store) -> Option<Entry> {
    let id = app::id(root)?;
    if root.is_symlink() || store.state(&id, access::BACKEND) != State::Allowed {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let manifest = access::manifest(&root);
    let script = manifest.backend?;
    app::resolve(&root, &script)?;
    Some(Entry {
        manifest: fs::read(root.join("app.json")).ok()?,
        grants: manifest
            .access
            .iter()
            .map(|kind| store.state(&id, kind))
            .collect(),
        inode: root.metadata().ok()?.ino(),
        root,
        script,
    })
}

struct Running {
    entry: Entry,
    desk: Rc<Desk>,
    view: WebView,
    _files: gio::FileMonitor,
    started: Instant,
    failed: Rc<Cell<bool>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.failed.set(true);
        self.desk.end();
        self.view.terminate_web_process();
    }
}

struct Host {
    apps: Apps,
    store: Store,
    live: RefCell<HashMap<String, Running>>,
    retries: RefCell<HashMap<String, (Instant, u32)>>,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    /// What the person was told about each app since they logged in.
    told: RefCell<HashMap<String, HashSet<String>>>,
}

/// How many notifications one app's script can cause in a login. A script
/// could otherwise ask for one thing after another to fill the screen.
const TOLD: usize = 6;

impl Host {
    /// A script with no window has nowhere to show the desktop's notice.
    /// The person gets a notification under the app's name instead, once
    /// for each thing in a login.
    fn tell(&self, id: &str, name: &str, title: &str, text: &str) {
        let mut told = self.told.borrow_mut();
        let said = told.entry(id.to_owned()).or_default();
        if said.len() >= TOLD || !said.insert(text.to_owned()) {
            return;
        }
        if let Some(dir) = notes::dir()
            && let Err(error) = notes::post(&dir, Some(id), name, title, text)
        {
            eprintln!("Could not tell the person about {id}: {error}");
        }
    }

    fn reconcile(self: &Rc<Self>) {
        let mut wanted: HashMap<_, _> = self
            .apps
            .roots()
            .into_iter()
            .filter_map(|root| Some((app::id(&root)?, permitted(&root, &self.store)?)))
            .collect();
        self.retries
            .borrow_mut()
            .retain(|id, _| wanted.contains_key(id));
        self.live.borrow_mut().retain(|id, running| {
            if Some(&running.entry) != wanted.get(id) || running.failed.get() {
                return false;
            }
            wanted.remove(id);
            true
        });
        for (id, entry) in wanted {
            if self
                .retries
                .borrow()
                .get(&id)
                .is_some_and(|(when, _)| *when > Instant::now())
            {
                continue;
            }
            let desk = Desk::new(&entry.root, &id);
            let weak = Rc::downgrade(self);
            let name = desk.name();
            desk.on_warning({
                let (weak, id, name) = (weak.clone(), id.clone(), name.clone());
                move |text, _| {
                    if let Some(host) = weak.upgrade() {
                        let title = format!("{name} was stopped in the background");
                        host.tell(&id, &name, &title, text);
                    }
                }
            });
            let view = app::backend_view(&desk, &entry.script);
            let failed = Rc::new(Cell::new(false));
            let files = surface::watch(&entry.root, {
                let weak = weak.clone();
                let failed = failed.clone();
                move || {
                    if let Some(host) = weak.upgrade() {
                        failed.set(true);
                        host.reconcile();
                    }
                }
            });
            view.connect_web_process_terminated({
                let id = id.clone();
                let failed = failed.clone();
                move |_, _| {
                    if failed.replace(true) {
                        return;
                    }
                    let Some(host) = weak.upgrade() else { return };
                    let mut retries = host.retries.borrow_mut();
                    let reset = host
                        .live
                        .borrow()
                        .get(&id)
                        .is_some_and(|r| r.started.elapsed() > Duration::from_secs(60));
                    let count = if reset {
                        0
                    } else {
                        retries.get(&id).map_or(0, |(_, n)| *n)
                    };
                    let wait = Duration::from_secs(1 << count.min(6));
                    retries.insert(id.clone(), (Instant::now() + wait, count + 1));
                    // A script that stops once starts again unseen. One
                    // that keeps stopping is said.
                    if count == 2 {
                        let title = format!("{name} keeps stopping in the background");
                        let text = "The desktop starts it again, less often each time. \
                            Turn it off in System, under Access.";
                        host.tell(&id, &name, &title, text);
                    }
                    let weak = weak.clone();
                    glib::timeout_add_local_once(wait, move || {
                        if let Some(host) = weak.upgrade() {
                            host.reconcile();
                        }
                    });
                }
            });
            view.load_uri(&format!("{}desktop/backend.html", app::address(&id)));
            self.live.borrow_mut().insert(
                id,
                Running {
                    entry,
                    desk,
                    view,
                    _files: files,
                    started: Instant::now(),
                    failed,
                },
            );
        }
    }
}

pub fn start(application: &gtk::Application, apps: Apps) {
    let Some(store) = Store::user() else {
        return;
    };
    let host = Rc::new(Host {
        apps,
        store,
        live: RefCell::default(),
        retries: RefCell::default(),
        monitors: RefCell::default(),
        told: RefCell::default(),
    });
    for dir in [Some(host.store.dir()), host.apps.theirs()]
        .into_iter()
        .flatten()
    {
        if let Err(error) = fs::create_dir_all(dir) {
            eprintln!("Cannot monitor app backends: {error}");
            continue;
        }
        let weak = Rc::downgrade(&host);
        host.monitors.borrow_mut().push(surface::follow(
            dir,
            Duration::from_millis(20),
            move || {
                if let Some(host) = weak.upgrade() {
                    host.reconcile();
                }
            },
        ));
    }
    host.reconcile();
    application.connect_shutdown(move |_| {
        host.monitors.borrow_mut().clear();
        host.live.borrow_mut().clear();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::{BACKEND, STORAGE};

    #[test]
    fn backend_needs_a_grant_and_a_packaged_module() {
        let dir = std::env::temp_dir().join(format!("clbr-backend-{}", glib::uuid_string_random()));
        let root = dir.join("apps/demo");
        let store = Store::new(dir.join("access"));
        let apps = Apps::new(dir.join("bundled"), Some(dir.join("apps")));
        fs::create_dir_all(&root).unwrap();
        let file = root.join("app.json");
        fs::write(
            &file,
            r#"{"name":"Demo","backend":"worker.js","access":["storage","background.run"]}"#,
        )
        .unwrap();
        fs::write(root.join("worker.js"), "").unwrap();
        let manifest = access::manifest(&root);
        assert_eq!(manifest.access, [STORAGE, BACKEND]);
        assert_eq!(access::list(&store, &apps)[0]["app"], "demo");
        assert!(access::apps(&apps).as_array().unwrap().is_empty());
        assert!(permitted(&root, &store).is_none());
        for state in [State::Denied, State::Allowed, State::Ask, State::Allowed] {
            store.set("demo", BACKEND, state).unwrap();
            assert_eq!(permitted(&root, &store).is_some(), state == State::Allowed);
        }
        let first = permitted(&root, &store).unwrap();
        store.set("demo", STORAGE, State::Allowed).unwrap();
        assert!(permitted(&root, &store).unwrap() != first);
        fs::remove_file(root.join("worker.js")).unwrap();
        assert!(permitted(&root, &store).is_none());
        std::os::unix::fs::symlink(store.dir().join("demo.json"), root.join("worker.js")).unwrap();
        assert!(permitted(&root, &store).is_none());
        fs::write(&file, r#"{"name":"Demo","access":["background.run"]}"#).unwrap();
        assert!(access::manifest(&root).access.is_empty());
        assert!(permitted(&root, &store).is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
