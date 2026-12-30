//! Connects to the internet for one app, from outside the app's sandbox.
//! The app has no network of its own. It reaches this helper over a socket
//! and asks for a tunnel to a site, and the helper opens one only if the
//! app's manifest lists the site and the person has allowed it.
use colibrium::{
    access::{self, State, Store},
    app,
    apps::Apps,
    net,
};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs},
    os::{
        fd::AsRawFd,
        unix::{
            fs::PermissionsExt,
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const PATIENCE: Duration = Duration::from_secs(10);

/// Why a tunnel was not opened. The app's host turns it into words for the person.
fn refuse(mut stream: &UnixStream, status: &str, why: &str) {
    let reply = format!("HTTP/1.1 {status}\r\nX-Clbr-Refused: {why}\r\nContent-Length: 0\r\n\r\n");
    let _ = stream.write_all(reply.as_bytes());
}

/// Whether the other end of the socket runs inside the app's own service.
/// Other apps can see the socket, and must not borrow this app's sites.
fn belongs(stream: &UnixStream, unit: &str) -> bool {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut size = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `peer` and `size` describe one `ucred` for the kernel to fill.
    let failed = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &raw mut size,
        )
    };
    let groups = fs::read_to_string(format!("/proc/{}/cgroup", peer.pid)).unwrap_or_default();
    failed == 0
        && groups
            .lines()
            .any(|line| line.ends_with(&format!("/{unit}")))
}

fn head(mut stream: &UnixStream) -> Option<String> {
    let mut head = Vec::new();
    while !head.windows(4).any(|end| end == b"\r\n\r\n") {
        let mut chunk = [0; 1024];
        let read = stream.read(&mut chunk).ok().filter(|read| *read > 0)?;
        head.extend_from_slice(&chunk[..read]);
        if head.len() > 8192 {
            return None;
        }
    }
    String::from_utf8(head).ok()
}

/// Whose tunnels this helper opens.
#[derive(Clone)]
enum Serves {
    /// One app, in a service of its own.
    One(PathBuf, String),
    /// Every app, for the desktop's host, which says each time which app
    /// it is asking for.
    All(Apps),
}

impl Serves {
    /// The app a request is for, if this helper serves it.
    fn app(&self, named: Option<&str>) -> Option<(PathBuf, String)> {
        match (self, named) {
            (Serves::One(root, id), named) if named.is_none_or(|name| name == id) => {
                Some((root.clone(), id.clone()))
            }
            (Serves::All(apps), Some(name)) if app::valid(name) => {
                let root = apps.root(name)?.canonicalize().ok()?;
                (app::id(&root).as_deref() == Some(name)).then(|| (root, name.to_owned()))
            }
            _ => None,
        }
    }
}

fn serve(stream: UnixStream, serves: &Serves, unit: &str) {
    let _ = stream.set_read_timeout(Some(PATIENCE));
    if !belongs(&stream, unit) {
        return refuse(&stream, "403 Forbidden", "peer");
    }
    let Some(head) = head(&stream) else {
        return refuse(&stream, "400 Bad Request", "request");
    };
    // The app's host names the app on a first line of its own.
    let named = head
        .strip_prefix("app ")
        .and_then(|rest| rest.split_once('\n'));
    let (named, request) = match named {
        Some((name, request)) => (Some(name), request),
        None => (None, head.as_str()),
    };
    let Some((root, id)) = serves.app(named) else {
        return refuse(&stream, "403 Forbidden", "app");
    };
    let (root, id) = (root.as_path(), id.as_str());
    let Some(site) = net::target(request) else {
        return refuse(&stream, "400 Bad Request", "request");
    };
    // Read both again for every tunnel, so a change takes effect at once.
    let manifest: Value = fs::read_to_string(root.join("app.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    if !net::sites(&manifest).contains(&site) {
        return refuse(&stream, "403 Forbidden", "unlisted");
    }
    let answer = Store::user().map(|store| store.state(id, access::NETWORK));
    match answer {
        Some(State::Allowed) => {}
        Some(State::Ask) => return refuse(&stream, "403 Forbidden", "ask"),
        _ => return refuse(&stream, "403 Forbidden", "off"),
    }
    let found: Vec<SocketAddr> = (site.0.as_str(), site.1)
        .to_socket_addrs()
        .map(Iterator::collect)
        .unwrap_or_default();
    if found.is_empty() {
        return refuse(&stream, "502 Bad Gateway", "unknown");
    }
    let out: Vec<&SocketAddr> = found.iter().filter(|a| net::public(a.ip())).collect();
    if out.is_empty() {
        return refuse(&stream, "403 Forbidden", "local");
    }
    let connect = |address: &&SocketAddr| TcpStream::connect_timeout(address, PATIENCE).ok();
    let Some(remote) = out.iter().find_map(connect) else {
        return refuse(&stream, "502 Bad Gateway", "unreachable");
    };
    let _ = stream.set_read_timeout(None);
    if (&stream)
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .is_err()
    {
        return;
    }
    // Bytes pass both ways untouched. The helper sees the site's name, never what is said.
    let (Ok(mut page), Ok(mut site)) = (stream.try_clone(), remote.try_clone()) else {
        return;
    };
    let back = thread::spawn(move || {
        let _ = std::io::copy(&mut site, &mut page);
        let _ = page.shutdown(Shutdown::Both);
        let _ = site.shutdown(Shutdown::Both);
    });
    let (mut page, mut site) = (stream, remote);
    let _ = std::io::copy(&mut page, &mut site);
    let _ = site.shutdown(Shutdown::Both);
    let _ = page.shutdown(Shutdown::Both);
    let _ = back.join();
}

fn main() {
    let mut args = std::env::args().skip(1).peekable();
    let usage = "usage: net <app directory> | --all <folder of apps>, <socket> <the service>";
    let all = args.next_if(|arg| arg == "--all").is_some();
    let (root, socket, unit) = (args.next(), args.next(), args.next());
    let (Some(root), Some(socket), Some(unit)) = (root, socket, unit) else {
        panic!("{usage}");
    };
    let root = Path::new(&root).canonicalize().expect(usage);
    let serves = match all {
        true => Serves::All(Apps::beside(&root)),
        false => {
            let id = app::id(&root).expect("app directory names use a-z, 0-9 and -");
            Serves::One(root, id)
        }
    };
    let socket = PathBuf::from(socket);
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).expect("expected to listen on the socket");
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))
        .expect("expected to keep the socket to this user");
    for stream in listener.incoming().flatten() {
        let (serves, unit) = (serves.clone(), unit.clone());
        thread::spawn(move || serve(stream, &serves, &unit));
    }
}
