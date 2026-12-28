//! For the desktop's own checks: puts a file on the clipboard, or says what
//! is on it. `clip offer text/plain file` stays until something else is
//! copied. `clip read image/png` writes what is copied, as that kind.
use colibrium::clip;
use std::{env, fs, io::Write, process::ExitCode};

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match words[..] {
        ["offer", kind, file] => fs::read(file)
            .map_err(|err| err.to_string())
            .and_then(|bytes| {
                let kinds: Vec<&str> = kind.split(',').collect();
                clip::offer(&kinds, bytes).map_err(str::to_owned)
            }),
        ["read", kind] => match clip::read(kind) {
            Ok(Some(bytes)) => std::io::stdout()
                .write_all(&bytes)
                .map_err(|err| err.to_string()),
            Ok(None) => Err(format!("nothing is copied as {kind}")),
            Err(err) => Err(err.to_string()),
        },
        _ => Err("clip offer <kind> <file>, or clip read <kind>".to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("clip: {why}");
            ExitCode::FAILURE
        }
    }
}
