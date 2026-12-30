//! Storage keys and event names are data. Only the Rust host selects the
//! app directory. No page supplies the sender or target application's ID.
use crate::{app, place};
use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use std::{
    fs, io,
    os::{
        fd::OwnedFd,
        unix::{fs::DirBuilderExt, net::UnixDatagram},
    },
    path::{Path, PathBuf},
};

pub(crate) fn private(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if dir.is_symlink() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

fn valid(key: &str) -> bool {
    (1..=96).contains(&key.len())
        && !key.starts_with('.')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

pub fn folder(id: &str) -> Option<PathBuf> {
    app::valid(id).then_some(())?;
    Some(place::state("app-data")?.join(id))
}

pub fn store(dir: &Path, action: &str, input: &Value) -> io::Result<Value> {
    let invalid = io::ErrorKind::InvalidInput;
    let key = input["key"]
        .as_str()
        .filter(|key| valid(key))
        .ok_or(invalid)?;
    private(dir)?;
    let path = dir.join(format!("{key}.json"));
    let lock = fs::File::open(dir)?;
    lock.lock()?;
    if path.is_symlink() {
        return Err(invalid.into());
    }
    match action {
        "storage.get" => match fs::read(path) {
            Ok(data) => Ok(serde_json::from_slice(&data)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Value::Null),
            Err(e) => Err(e),
        },
        "storage.set" => {
            let data = serde_json::to_vec(input.get("value").ok_or(invalid)?)?;
            if data.len() > 60 * 1024 {
                return Err(invalid.into());
            }
            if !path.exists() && fs::read_dir(dir)?.take(256).count() >= 256 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            let draft = dir.join(".writing");
            let _ = fs::remove_file(&draft);
            fs::write(&draft, data)?;
            fs::rename(draft, path)?;
            Ok(Value::Null)
        }
        "storage.remove" => {
            if path.exists() {
                fs::remove_file(path)?;
            }
            Ok(Value::Null)
        }
        _ => Err(invalid.into()),
    }
}

fn channels(id: &str) -> io::Result<PathBuf> {
    if !app::valid(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let dir = place::run("events")
        .ok_or(io::ErrorKind::NotFound)?
        .join(id);
    private(&dir)?;
    Ok(dir)
}

const LIMIT: usize = 16 * 1024;
/// Live messages are best effort. A newly opened page reads storage to catch up.
pub fn emit(id: &str, input: &Value) -> io::Result<()> {
    let data = serde_json::to_vec(input)?;
    if !input["name"].as_str().is_some_and(valid) || data.len() > LIMIT {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let sender = UnixDatagram::unbound()?;
    sender.set_nonblocking(true)?;
    for entry in fs::read_dir(channels(id)?)?.flatten() {
        let path = entry.path();
        if let Err(e) = sender.send_to(&data, &path)
            && e.kind() == io::ErrorKind::ConnectionRefused
        {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

pub struct Listener {
    path: PathBuf,
    source: glib::Source,
}
impl Listener {
    pub fn listen(id: &str, received: impl Fn(Value) + 'static) -> io::Result<Self> {
        let dir = channels(id)?;
        let path = dir.join(&glib::uuid_string_random()[..12]);
        let socket = UnixDatagram::bind(&path)?;
        socket.set_nonblocking(true)?;
        let socket = gio::Socket::from_fd(OwnedFd::from(socket)).map_err(io::Error::other)?;
        socket.set_blocking(false);
        let source = SocketExtManual::create_source(
            &socket,
            glib::IOCondition::IN,
            gio::Cancellable::NONE,
            None,
            glib::Priority::DEFAULT,
            move |socket, _| {
                let mut buf = [0; LIMIT];
                if let Ok(n) = socket.receive(&mut buf[..], gio::Cancellable::NONE)
                    && let Ok(data) = serde_json::from_slice(&buf[..n])
                {
                    received(data);
                }
                glib::ControlFlow::Continue
            },
        );
        source.attach(None);
        Ok(Self { path, source })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.source.destroy();
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_is_private_bounded_and_replaceable() {
        let root = std::env::temp_dir().join(format!("clbr-data-{}", glib::uuid_string_random()));
        let dir = root.join("demo");
        let item = json!({"key":"messages.1","value":[1,"hello",true]});
        store(&dir, "storage.set", &item).unwrap();
        assert_eq!(store(&dir, "storage.get", &item).unwrap(), item["value"]);
        assert_eq!(
            store(&root.join("other"), "storage.get", &item).unwrap(),
            Value::Null
        );
        for key in ["", "../other", "x/y", ".writing"] {
            assert!(store(&dir, "storage.set", &json!({"key":key,"value":1})).is_err());
        }
        assert!(
            store(
                &dir,
                "storage.set",
                &json!({"key":"messages.1","value":"a".repeat(61000+1024)})
            )
            .is_err()
        );
        assert_eq!(store(&dir, "storage.get", &item).unwrap(), item["value"]);
        store(&dir, "storage.remove", &item).unwrap();
        assert_eq!(store(&dir, "storage.get", &item).unwrap(), Value::Null);
        for i in 0..256 {
            store(&dir, "storage.set", &json!({"key":i.to_string(),"value":i})).unwrap();
        }
        assert_eq!(
            store(&dir, "storage.set", &item).unwrap_err().kind(),
            io::ErrorKind::StorageFull
        );
        store(&dir, "storage.set", &json!({"key":"1","value":2})).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_named_bounded_events_are_accepted() {
        assert!(emit("a", &json!({"name":"../../x"})).is_err());
        assert!(emit("a", &json!({"name":"ok","data":"!".repeat(LIMIT)})).is_err());
        assert!(emit("../bad", &json!({"name":"ok"})).is_err());
    }
}
