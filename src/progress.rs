//! How far a change to the software has come, read from what pacman and
//! makepkg print while they work. The agent passes it on to the apps that
//! follow the change, so the person sees more than a button that waits.

/// The steps of a change, by the names apps are given.
pub const PREPARING: &str = "preparing";
/// The password card is showing and nothing moves until it is answered.
pub const ASKING: &str = "asking";
/// What a community build needs to be built is being installed.
pub const NEEDS: &str = "needs";
pub const DOWNLOADING: &str = "downloading";
pub const UNPACKING: &str = "unpacking";
pub const BUILDING: &str = "building";
pub const PACKING: &str = "packing";
pub const INSTALLING: &str = "installing";
pub const REMOVING: &str = "removing";

/// A step and how much of it is done, from 0 to 1, when that can be told.
pub type Told = (&'static str, Option<f64>);

/// Follows pacman as it installs or removes `total` packages. `doing` is
/// the step to name while it does.
pub struct Pacman {
    doing: &'static str,
    total: usize,
    begun: usize,
    now: Option<Told>,
}

impl Pacman {
    pub fn new(doing: &'static str, total: usize) -> Self {
        Pacman {
            doing,
            total,
            begun: 0,
            now: None,
        }
    }

    /// Takes one line pacman printed and gives where the work is now.
    /// The first line of all means the password was accepted.
    pub fn hear(&mut self, line: &str) -> Told {
        let line = line.trim();
        let mut words = line.split(' ');
        let each = matches!(
            words.next(),
            Some("installing" | "upgrading" | "reinstalling" | "downgrading" | "removing")
        ) && line.ends_with("...")
            && words.count() == 1;
        let now = if line == ":: Retrieving packages..." {
            // pacman fetches several at once and says nothing in between.
            (DOWNLOADING, None)
        } else if line == ":: Processing package changes..." {
            (self.doing, Some(0.0))
        } else if each {
            // The line names the package pacman starts on.
            self.begun += 1;
            let done = (self.begun - 1) as f64 / self.total.max(self.begun) as f64;
            (self.doing, Some(done))
        } else if line.starts_with(":: Running post-transaction hooks") {
            (self.doing, Some(1.0))
        } else {
            self.now.unwrap_or((self.doing, None))
        };
        self.now = Some(now);
        now
    }
}

/// Follows makepkg through the log of a build, which is read as it grows.
pub struct Makepkg {
    now: Told,
    /// The end of the last piece read, when its line was not yet whole.
    rest: String,
}

impl Default for Makepkg {
    fn default() -> Self {
        Makepkg {
            now: (DOWNLOADING, None),
            rest: String::new(),
        }
    }
}

/// The share curl's meter gives for the file it is fetching: the first
/// figure of a line, once it knows how large the file is.
fn fetched(line: &str) -> Option<f64> {
    let mut figures = line.split_whitespace();
    let share: u8 = figures.next()?.parse().ok()?;
    let size = figures.next()?;
    let known = size != "0" && size.starts_with(|first: char| first.is_ascii_digit());
    (known && share <= 100 && figures.count() >= 2).then_some(f64::from(share) / 100.0)
}

impl Makepkg {
    /// Takes the next piece of the log and gives where the build is now.
    pub fn hear(&mut self, piece: &str) -> Told {
        let text = std::mem::take(&mut self.rest) + piece;
        // curl redraws its meter on one line, so a return ends a line too.
        let mut lines: Vec<&str> = text.split(['\n', '\r']).collect();
        let rest = lines.pop().unwrap_or_default();
        for line in lines {
            let stage = line.strip_prefix("==> ");
            let starts = |with: &str| stage.is_some_and(|stage| stage.starts_with(with));
            if starts("Retrieving sources") {
                self.now = (DOWNLOADING, None);
            } else if starts("Validating") || starts("Extracting") {
                self.now = (UNPACKING, None);
            } else if starts("Starting prepare") || starts("Starting build") {
                self.now = (BUILDING, None);
            } else if starts("Starting package")
                || starts("Entering fakeroot")
                || starts("Creating package")
            {
                self.now = (PACKING, None);
            } else if self.now.0 == DOWNLOADING {
                if line.starts_with("  -> ") {
                    // The next file starts from nothing.
                    self.now = (DOWNLOADING, None);
                } else if let Some(share) = fetched(line) {
                    self.now = (DOWNLOADING, Some(share));
                }
            }
        }
        self.rest = rest.to_owned();
        self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_pacman_through_an_install() {
        let mut pacman = Pacman::new(INSTALLING, 2);
        // Any first line says the password was taken.
        assert_eq!(pacman.hear("resolving dependencies..."), (INSTALLING, None));
        assert_eq!(
            pacman.hear(":: Retrieving packages..."),
            (DOWNLOADING, None)
        );
        let fetching = " iana-etc-20260617-1-any downloading...";
        assert_eq!(pacman.hear(fetching), (DOWNLOADING, None));
        assert_eq!(pacman.hear("checking keyring..."), (DOWNLOADING, None));
        assert_eq!(
            pacman.hear(":: Processing package changes..."),
            (INSTALLING, Some(0.0))
        );
        assert_eq!(
            pacman.hear("installing iana-etc..."),
            (INSTALLING, Some(0.0))
        );
        assert_eq!(
            pacman.hear("Optional dependencies for iana-etc"),
            (INSTALLING, Some(0.0))
        );
        assert_eq!(
            pacman.hear("upgrading filesystem..."),
            (INSTALLING, Some(0.5))
        );
        assert_eq!(
            pacman.hear(":: Running post-transaction hooks..."),
            (INSTALLING, Some(1.0))
        );
    }

    #[test]
    fn a_share_never_passes_one_when_pacman_does_more_than_planned() {
        let mut pacman = Pacman::new(REMOVING, 1);
        pacman.hear("removing one...");
        assert_eq!(pacman.hear("removing two..."), (REMOVING, Some(0.5)));
        // What a package says for itself is not a package.
        assert_eq!(
            pacman.hear("installing the fonts now..."),
            (REMOVING, Some(0.5))
        );
    }

    #[test]
    fn reads_how_much_of_a_file_has_come() {
        let new =
            " 45   120M  45  54.0M   0      0  10.2M      0   0:00:11   0:00:05   0:00:06  10.5M";
        assert_eq!(fetched(new), Some(0.45));
        assert_eq!(
            fetched("100 1024k 100 1024k 0 0 2100k 0 0:00:01"),
            Some(1.0)
        );
        // Before the size is known, and the meter's own headings.
        assert_eq!(
            fetched("  0      0   0      0   0      0      0      0"),
            None
        );
        assert_eq!(
            fetched("  % Total    % Received % Xferd  Average Speed"),
            None
        );
        assert_eq!(fetched("    code.tar.gz ... Passed"), None);
    }

    #[test]
    fn follows_makepkg_through_a_build_read_in_pieces() {
        let mut build = Makepkg::default();
        let begun = "==> Making package: code-bin 1.0-1\n==> Retrieving sources...\n  -> Downloading code.tar.gz...\n  % Total    % Received\n";
        assert_eq!(build.hear(begun), (DOWNLOADING, None));
        // A meter line that is not whole yet says nothing.
        assert_eq!(
            build.hear("\r 12   120M  12  14.4M   0      0"),
            (DOWNLOADING, None)
        );
        assert_eq!(
            build
                .hear("  10.2M      0   0:00:11\r 80   120M  80  96.0M   0      0  10.2M      0\r"),
            (DOWNLOADING, Some(0.8))
        );
        assert_eq!(
            build.hear("\n  -> Downloading icon.png...\n"),
            (DOWNLOADING, None)
        );
        assert_eq!(
            build.hear(
                "==> Validating source files with sha256sums...\n    code.tar.gz ... Passed\n"
            ),
            (UNPACKING, None)
        );
        assert_eq!(build.hear("==> Extracting sources...\n"), (UNPACKING, None));
        // What a build prints for itself is not a meter once the downloads are over.
        assert_eq!(
            build.hear("==> Starting build()...\n 50 100 50 50 0 0\n"),
            (BUILDING, None)
        );
        assert_eq!(
            build.hear("==> Entering fakeroot environment...\n==> Starting package()...\n"),
            (PACKING, None)
        );
        assert_eq!(
            build.hear("==> Creating package \"code-bin\"...\n  -> Compressing package...\n"),
            (PACKING, None)
        );
    }
}
