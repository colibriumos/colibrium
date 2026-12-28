//! Where the desktop keeps what is the person's. The programs name every
//! such folder here and nowhere else, and the scripts name the same ones in
//! `scripts/places`.
//!
//! | Folder                      | What is in it                                   |
//! | --------------------------- | ----------------------------------------------- |
//! | `~/.config/colibrium`       | what the person chose: the look, the picture behind everything, shortcuts, the times before it locks and sleeps, their own themes |
//! | `~/.local/state/colibrium`  | what this computer remembers: the answers about access, the monitors' layout, what the compositor said |
//! | `~/.local/share/colibrium`  | what the person installed                       |
//! | `~/.cache/colibrium`        | what can be made again                          |
//! | `$XDG_RUNTIME_DIR/clbr-*`   | what lasts as long as the login                 |
//!
//! The desktop's own files are the system's, and nobody but root writes
//! them. Installed, its programs and start scripts are in
//! `/usr/lib/colibrium`, and what it comes with and does not run, which is
//! its apps, themes and pictures, in `/usr/share/colibrium`. Anywhere
//! else, as in a development tree, both are one folder.
//!
//! Only the first of the person's folders is worth a copy on another computer: a layout of monitors
//! or an answer about access belongs to the computer it was given on.
//!
//! The session may say where each of the person's folders is. Only a whole
//! path counts: anything else is taken as not said, as the scripts do too.
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

/// The desktop's folder in each of the person's.
const OURS: &str = "colibrium";
/// What every folder that lasts as long as the login begins with.
const RUN: &str = "clbr-";
/// Where the programs are under a prefix such as `/usr`, and where what
/// comes with them is.
const PROGRAMS: &str = "lib/colibrium";
const SHARED: &str = "share/colibrium";

/// The folder the desktop's programs and start scripts are in: the one
/// this program is in.
pub fn programs() -> Option<PathBuf> {
    Some(env::current_exe().ok()?.parent()?.to_owned())
}

/// The folder of what comes with the desktop and is not run, for programs
/// in the folder given.
pub fn shared_of(programs: &Path) -> PathBuf {
    // The prefix is what is left without the two names at the end.
    match programs.ancestors().nth(2) {
        Some(prefix) if prefix.is_absolute() && programs.ends_with(PROGRAMS) => prefix.join(SHARED),
        _ => programs.to_owned(),
    }
}

/// One of the folders that come with the desktop: `themes`, `backgrounds`.
pub fn shared(name: &str) -> Option<PathBuf> {
    Some(shared_of(&programs()?).join(name))
}

/// One of the person's folders that the desktop keeps a folder in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What the person chose.
    Choices,
    /// What this computer remembers.
    State,
    /// What the person installed.
    Data,
    /// What can be made again.
    Cache,
}

impl Kind {
    /// What the session calls the folder, and where it is when the session
    /// does not say.
    const fn named(self) -> (&'static str, &'static str) {
        match self {
            Self::Choices => ("XDG_CONFIG_HOME", ".config"),
            Self::State => ("XDG_STATE_HOME", ".local/state"),
            Self::Data => ("XDG_DATA_HOME", ".local/share"),
            Self::Cache => ("XDG_CACHE_HOME", ".cache"),
        }
    }
}

fn whole(path: OsString) -> Option<PathBuf> {
    Some(PathBuf::from(path)).filter(|path| path.is_absolute())
}

/// One of the person's folders, not the desktop's in it. `said` gives what
/// the session says of a name, as `std::env::var_os` does.
pub fn theirs(kind: Kind, said: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let (name, usual) = kind.named();
    said(name)
        .and_then(whole)
        .or_else(|| Some(said("HOME").and_then(whole)?.join(usual)))
}

/// The desktop's folder of a kind.
pub fn folder(kind: Kind, said: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    Some(theirs(kind, said)?.join(OURS))
}

fn here(kind: Kind, name: &str) -> Option<PathBuf> {
    Some(folder(kind, |name| env::var_os(name))?.join(name))
}

/// Something the person chose, by its name: `look`, `keys`.
pub fn choice(name: &str) -> Option<PathBuf> {
    here(Kind::Choices, name)
}

/// Something this computer remembers.
pub fn state(name: &str) -> Option<PathBuf> {
    here(Kind::State, name)
}

/// Something the person installed.
pub fn data(name: &str) -> Option<PathBuf> {
    here(Kind::Data, name)
}

/// Something that can be made again.
pub fn cache(name: &str) -> Option<PathBuf> {
    here(Kind::Cache, name)
}

/// The session's own folder, which is gone at logout.
pub fn session() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR").and_then(whole)
}

/// Something of the desktop's in a session's folder: `clbr-` and its name.
pub fn lasting(session: &Path, name: &str) -> PathBuf {
    session.join(format!("{RUN}{name}"))
}

/// Something that lasts as long as the login.
pub fn run(name: &str) -> Option<PathBuf> {
    Some(lasting(&session()?, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said<'a>(all: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        |name| {
            let found = all.iter().find(|(known, _)| *known == name);
            found.map(|(_, value)| OsString::from(value))
        }
    }

    #[test]
    fn each_kind_has_a_folder_of_its_own_under_the_persons() {
        let home = [("HOME", "/home/ada")];
        let at = |kind| folder(kind, said(&home)).unwrap();
        assert_eq!(at(Kind::Choices), Path::new("/home/ada/.config/colibrium"));
        assert_eq!(
            at(Kind::State),
            Path::new("/home/ada/.local/state/colibrium")
        );
        assert_eq!(
            at(Kind::Data),
            Path::new("/home/ada/.local/share/colibrium")
        );
        assert_eq!(at(Kind::Cache), Path::new("/home/ada/.cache/colibrium"));
    }

    #[test]
    fn the_session_may_say_where_a_folder_is() {
        let all = [("HOME", "/home/ada"), ("XDG_CONFIG_HOME", "/data/settings")];
        assert_eq!(
            folder(Kind::Choices, said(&all)).unwrap(),
            Path::new("/data/settings/colibrium")
        );
        // What it says of one folder says nothing of another.
        assert_eq!(
            folder(Kind::State, said(&all)).unwrap(),
            Path::new("/home/ada/.local/state/colibrium")
        );
        // It is enough without knowing the person's own folder.
        let alone = [("XDG_STATE_HOME", "/run/user/1000/clbr-login")];
        assert_eq!(
            folder(Kind::State, said(&alone)).unwrap(),
            Path::new("/run/user/1000/clbr-login/colibrium")
        );
        assert_eq!(folder(Kind::Cache, said(&alone)), None);
    }

    #[test]
    fn only_a_whole_path_counts() {
        for odd in ["", "settings", "./settings", "~/settings"] {
            let all = [("HOME", "/home/ada"), ("XDG_CONFIG_HOME", odd)];
            assert_eq!(
                folder(Kind::Choices, said(&all)).unwrap(),
                Path::new("/home/ada/.config/colibrium"),
                "{odd:?}"
            );
        }
        assert_eq!(folder(Kind::Choices, said(&[("HOME", "ada")])), None);
        assert_eq!(folder(Kind::Choices, said(&[])), None);
    }

    #[test]
    fn what_comes_with_the_desktop_is_beside_its_programs_or_under_share() {
        let of = |programs: &str| shared_of(Path::new(programs));
        assert_eq!(of("/usr/lib/colibrium"), Path::new("/usr/share/colibrium"));
        assert_eq!(
            of("/usr/local/lib/colibrium"),
            Path::new("/usr/local/share/colibrium")
        );
        // Anywhere else it is all one folder.
        for one in [
            "/opt/colibrium",
            "/home/ada/colibrium/target/desktop",
            "/usr/lib",
        ] {
            assert_eq!(of(one), Path::new(one));
        }
        assert_eq!(of("lib/colibrium"), Path::new("lib/colibrium"));
    }

    #[test]
    fn what_lasts_as_long_as_the_login_is_named_alike() {
        assert_eq!(
            lasting(Path::new("/run/user/1000"), "clips"),
            Path::new("/run/user/1000/clbr-clips")
        );
    }
}
