//! Holds one thing on the clipboard until something else is copied.
//!
//! `keep image/png <file>` reads the file once and offers it as that kind.
//! Several kinds are given with commas between, for a text that programs
//! ask for under different names.
//! What is copied stays with the program that offered it, so the desktop's
//! own programs that copy something become this small one, which does only
//! that.
//!
//! Started as a service that says when it is ready, it says so once the
//! compositor has what it offers, so whoever started it can paste then.
use colibrium::{clip, notes};
use std::{
    env, fs,
    os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr, UnixDatagram},
        },
    },
    process::ExitCode,
};

/// Tells systemd this service has started, if systemd asked to be told.
fn ready() {
    let (Some(to), Ok(socket)) = (env::var_os("NOTIFY_SOCKET"), UnixDatagram::unbound()) else {
        return;
    };
    // A name that starts with @ is not a file.
    let told = match to.as_bytes().strip_prefix(b"@") {
        Some(name) => {
            SocketAddr::from_abstract_name(name).and_then(|to| socket.send_to_addr(b"READY=1", &to))
        }
        None => socket.send_to(b"READY=1", &to),
    };
    if told.is_err() {
        eprintln!("keep: could not say it is ready");
    }
}

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let [kind, file] = &words[..] else {
        eprintln!("keep: give it a kind, such as image/png, and a file");
        return ExitCode::FAILURE;
    };
    let kept = fs::read(file)
        .map_err(|_| "What was copied could not be read.")
        .and_then(|bytes| clip::offer_then(&kind.split(',').collect::<Vec<_>>(), bytes, ready));
    let Err(why) = kept else {
        return ExitCode::SUCCESS;
    };
    // Nothing here happens in silence.
    let title = "Nothing was copied";
    let posted = notes::dir().map(|dir| notes::post(&dir, None, "Clipboard", title, why));
    if !matches!(posted, Some(Ok(_))) {
        eprintln!("keep: {title}. {why}");
    }
    ExitCode::FAILURE
}
