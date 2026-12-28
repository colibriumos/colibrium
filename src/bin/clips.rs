//! Remembers what the person copies: text and pictures, the last fifty.
//!
//! `clips` runs for as long as the person is logged in. The compositor
//! tells it of every copy, and it reads what was copied and keeps it in a
//! folder that is in memory. A copy that a password manager marked as a
//! secret is never read. It shows nothing and answers nobody: the host of
//! an app that is allowed reads the folder.
use colibrium::{clip, clips};
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(dir) = clips::dir() else {
        eprintln!("clips: there is nowhere to keep what is copied");
        return ExitCode::FAILURE;
    };
    let heard = clip::watch(clips::MOST, clips::wanted, |kind, bytes| {
        if let Err(why) = clips::add(&dir, kind, &bytes) {
            eprintln!("clips: a copy was not kept: {why}");
        }
    });
    match heard {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("clips: {why}");
            ExitCode::FAILURE
        }
    }
}
