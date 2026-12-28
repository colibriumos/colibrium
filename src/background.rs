//! The picture behind everything: which pictures there are to choose from,
//! which one is chosen, and choosing one. A page names a picture by the `id`
//! the list gave it and never by a file's place.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// The folder of pictures that come with the desktop, inside its home.
pub const OURS: &str = "backgrounds";
/// The folder of the person's own pictures, inside their home.
pub const THEIRS: &str = "Pictures/backgrounds";
/// The picture shown when none was chosen. With that one taken out, the
/// first of the desktop's own by file name shows.
pub const USUAL: &str = "eclipse.png";
/// The script that shows the chosen picture, inside the desktop's home.
pub const SHOW: &str = "start-wallpaper";
/// No more pictures than this are offered.
const MOST: usize = 200;
/// A small copy is no wider than this.
pub const SMALL: i32 = 1280;

/// One picture that can go behind everything.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// What a page calls it. It says nothing of where the file is.
    pub id: String,
    /// What the person reads: the file's name without its ending.
    pub name: String,
    pub file: PathBuf,
    /// Whether it is the person's own, not one that came with the desktop.
    pub own: bool,
}

/// Where the choice is kept: a link to the picture, which no deploy writes
/// over.
pub fn choice() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(home()?.join(".local/state")))?;
    Some(state.join("colibrium/background"))
}

/// The person's own pictures.
pub fn theirs() -> Option<PathBuf> {
    Some(home()?.join(THEIRS))
}

/// Where small copies are kept, so each is made once.
pub fn kept() -> Option<PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let cache = cache.or_else(|| Some(home()?.join(".cache")))?;
    Some(cache.join("colibrium/backgrounds"))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The pictures in the desktop's folder and the person's, by name. Only
/// plain files that end as a picture does are taken, and nothing below
/// either folder.
pub fn pictures(ours: &Path, theirs: Option<&Path>) -> Vec<Picture> {
    let mut found = Vec::new();
    for (folder, own) in [(Some(ours), false), (theirs, true)] {
        let Some(entries) = folder.and_then(|folder| fs::read_dir(folder).ok()) else {
            continue;
        };
        for file in entries.flatten().map(|entry| entry.path()) {
            let ending = file.extension().and_then(|ending| ending.to_str());
            let known = ending.is_some_and(|ending| {
                ["png", "jpg", "jpeg"].contains(&ending.to_ascii_lowercase().as_str())
            });
            let stem = file.file_stem().and_then(|stem| stem.to_str());
            let (true, Some(stem), true) = (known, stem, file.is_file()) else {
                continue;
            };
            found.push(Picture {
                id: format!("{:016x}", mark(file.as_os_str().as_encoded_bytes())),
                name: name(stem),
                file,
                own,
            });
        }
    }
    found.sort_by_key(|picture| (picture.name.to_lowercase(), picture.own));
    found.truncate(MOST);
    found
}

/// A file's name as the person reads it: "neon-rain" is "Neon Rain".
fn name(stem: &str) -> String {
    let all = stem.split(['-', '_', ' ']).filter(|word| !word.is_empty());
    let told: Vec<&str> = all.clone().filter(|word| !measure(word)).collect();
    let words = if told.is_empty() { all.collect() } else { told };
    let words = words.into_iter().map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|first| first.to_uppercase().to_string());
        first.unwrap_or_default() + letters.as_str()
    });
    words.collect::<Vec<_>>().join(" ")
}

/// Whether a word of a file's name says a size or a number in a list, as
/// "3840x2160" and "14973" do, and so says nothing to the person.
fn measure(word: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let size = word
        .split_once(['x', 'X'])
        .is_some_and(|(wide, high)| digits(wide) && digits(high));
    size || (word.len() >= 4 && digits(word))
}

/// The hue of a colour as a share of the way round, how light it is and
/// how full, each from 0 to 1.
fn hue([red, green, blue]: [u8; 3]) -> (f64, f64, f64) {
    let [red, green, blue] = [red, green, blue].map(|part| f64::from(part) / 255.0);
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let (light, spread) = ((most + least) / 2.0, most - least);
    if spread == 0.0 {
        return (0.0, light, 0.0);
    }
    let full = spread / (1.0 - (2.0 * light - 1.0).abs());
    let turn = match most {
        most if most == red => ((green - blue) / spread).rem_euclid(6.0),
        most if most == green => (blue - red) / spread + 2.0,
        _ => (red - green) / spread + 4.0,
    };
    (turn / 6.0, light, full)
}

/// Up to five colours that stand out in a picture, one for each hue that
/// has room in it, the one with the most room first. Greys, and what is
/// nearly black or white, are passed over: such a colour says nothing as
/// an accent. A picture with no colour to speak of gives none.
pub fn vivid(pixels: impl Iterator<Item = [u8; 3]>) -> Vec<[u8; 3]> {
    const HUES: usize = 12;
    let mut hues: Vec<Vec<(f64, [u8; 3])>> = vec![Vec::new(); HUES];
    let mut all = 0_usize;
    for pixel in pixels {
        all += 1;
        let (turn, light, full) = hue(pixel);
        if full > 0.4 && light > 0.3 && light < 0.8 {
            let which = ((turn * HUES as f64 + 0.5) as usize) % HUES;
            // The fullest colours of middling lightness count for most.
            hues[which].push((full * (1.0 - (light - 0.58).abs()), pixel));
        }
    }
    // A hue has room when more than one pixel in 250 is of it.
    let mut roomy: Vec<_> = hues
        .into_iter()
        .filter(|hue| hue.len() * 250 > all)
        .collect();
    roomy.sort_by_key(|hue| std::cmp::Reverse(hue.len()));
    roomy.truncate(5);
    let stands = |mut hue: Vec<(f64, [u8; 3])>| {
        hue.sort_by(|one, other| other.0.total_cmp(&one.0));
        let best = &hue[..(hue.len() / 5).max(1)];
        let mean = |part: usize| {
            let sum: f64 = best.iter().map(|(_, pixel)| f64::from(pixel[part])).sum();
            (sum / best.len() as f64).round() as u8
        };
        [mean(0), mean(1), mean(2)]
    };
    roomy.into_iter().map(stands).collect()
}

/// A number that stands for these bytes, the same on every run.
fn mark(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |mark, byte| {
        (mark ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The picture that shows now, among `pictures`: the one the choice leads
/// to, or the usual one when nothing was chosen. None when the choice is a
/// picture from somewhere else.
pub fn chosen<'a>(pictures: &'a [Picture], choice: &Path, ours: &Path) -> Option<&'a Picture> {
    let shown = match choice.is_file() {
        true => fs::canonicalize(choice).ok()?,
        false => match fs::canonicalize(ours.join(USUAL)) {
            Ok(usual) => usual,
            // The usual one is gone: the first of the desktop's own shows,
            // as the script that shows it does.
            Err(_) => {
                return pictures
                    .iter()
                    .filter(|picture| !picture.own)
                    .min_by(|one, other| one.file.file_name().cmp(&other.file.file_name()));
            }
        },
    };
    pictures
        .iter()
        .find(|picture| fs::canonicalize(&picture.file).is_ok_and(|file| file == shown))
}

/// Makes `picture` the choice. The link is made beside the old one and
/// takes its place in one step, so there is always a choice to show.
pub fn choose(choice: &Path, picture: &Path) -> io::Result<()> {
    let folder = choice.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let next = folder.join(format!(".background.{}", std::process::id()));
    let _ = fs::remove_file(&next);
    std::os::unix::fs::symlink(picture, &next)?;
    fs::rename(&next, choice).inspect_err(|_| {
        let _ = fs::remove_file(&next);
    })
}

/// Where the small copy of a picture is kept. A picture that changes gets a
/// new copy, since the place is named after its size and age too.
pub fn small(kept: &Path, picture: &Path) -> Option<PathBuf> {
    let about = fs::metadata(picture).ok()?;
    let age = about.modified().ok()?;
    let age = age.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let said = format!("{}\n{}\n{age}", picture.display(), about.len());
    Some(kept.join(format!("{:016x}.jpg", mark(said.as_bytes()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("clbr-background-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn picks_the_colours_that_stand_out_and_passes_over_greys() {
        let of = |colour: [u8; 3], count: usize| std::iter::repeat_n(colour, count);
        let picture = of([20, 20, 24], 4000)
            .chain(of([128, 128, 128], 3000))
            .chain(of([240, 60, 40], 600))
            .chain(of([200, 80, 70], 300))
            .chain(of([40, 110, 230], 400))
            .chain(of([60, 220, 120], 10));
        let found = vivid(picture);
        // Red has the most room, then blue. Ten green pixels in eight thousand are too few.
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], [240, 60, 40]);
        assert_eq!(found[1], [40, 110, 230]);
        assert!(vivid(of([128, 128, 128], 100)).is_empty());
        assert!(vivid(std::iter::empty()).is_empty());
        let (turn, light, full) = hue([255, 0, 0]);
        assert_eq!((turn, light, full), (0.0, 0.5, 1.0));
        assert!((hue([0, 0, 255]).0 - 2.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn names_a_picture_without_its_size_or_its_number() {
        assert_eq!(name("neon-rain"), "Neon Rain");
        assert_eq!(name("dreamy-landscape-3840x2160-14973"), "Dreamy Landscape");
        assert_eq!(name("bloom_2"), "Bloom 2");
        assert_eq!(name("route 66"), "Route 66");
        assert_eq!(name("1920x1080"), "1920x1080");
        assert_eq!(name("2077"), "2077");
    }

    #[test]
    fn lists_pictures_from_both_folders_by_name_and_nothing_else() {
        let root = folder("lists");
        let (ours, theirs) = (root.join("ours"), root.join("theirs"));
        for folder in [&ours, &theirs, &ours.join("inner.png")] {
            fs::create_dir_all(folder).unwrap();
        }
        for file in [
            "sunset.png",
            "neon-rain.png",
            "notes.txt",
            "inner.png/deep.png",
        ] {
            fs::write(ours.join(file), "x").unwrap();
        }
        for file in ["my_dune.JPG", "script.sh"] {
            fs::write(theirs.join(file), "x").unwrap();
        }
        let found = pictures(&ours, Some(&theirs));
        let names: Vec<_> = found
            .iter()
            .map(|each| (each.name.as_str(), each.own))
            .collect();
        assert_eq!(
            names,
            [("My Dune", true), ("Neon Rain", false), ("Sunset", false)]
        );
        // An id is letters and digits only, differs for each, and is the same the next time.
        assert!(
            found
                .iter()
                .all(|each| each.id.len() == 16 && each.id.chars().all(|c| c.is_ascii_hexdigit()))
        );
        assert_ne!(found[0].id, found[1].id);
        assert_eq!(found, pictures(&ours, Some(&theirs)));
        // With no folder of the person's, the desktop's own are still there.
        assert_eq!(pictures(&ours, Some(&root.join("none"))).len(), 2);
        assert_eq!(pictures(&ours, None).len(), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_choice_is_a_link_that_is_swapped_in_one_step() {
        let root = folder("choice");
        let ours = root.join("ours");
        fs::create_dir_all(&ours).unwrap();
        for file in ["sunset.png", "eclipse.png", "bloom.png"] {
            fs::write(ours.join(file), file).unwrap();
        }
        let found = pictures(&ours, None);
        let choice = root.join("state/colibrium/background");
        // Nothing chosen: the usual picture shows.
        assert_eq!(chosen(&found, &choice, &ours).unwrap().name, "Eclipse");
        // With the usual one taken out, the first by file name does.
        let fewer: Vec<_> = found
            .iter()
            .filter(|each| each.name != "Eclipse")
            .cloned()
            .collect();
        fs::rename(ours.join(USUAL), ours.join("kept.aside")).unwrap();
        assert_eq!(chosen(&fewer, &choice, &ours).unwrap().name, "Bloom");
        fs::rename(ours.join("kept.aside"), ours.join(USUAL)).unwrap();
        choose(&choice, &found[0].file).unwrap();
        assert_eq!(chosen(&found, &choice, &ours).unwrap().name, "Bloom");
        assert_eq!(fs::read_link(&choice).unwrap(), found[0].file);
        // Chosen again, the old link is replaced and nothing is left beside it.
        choose(&choice, &found[2].file).unwrap();
        assert_eq!(chosen(&found, &choice, &ours).unwrap().name, "Sunset");
        assert_eq!(fs::read_dir(choice.parent().unwrap()).unwrap().count(), 1);
        // A choice from somewhere else is none of the pictures offered.
        fs::write(root.join("other.png"), "other").unwrap();
        choose(&choice, &root.join("other.png")).unwrap();
        assert_eq!(chosen(&found, &choice, &ours), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_small_copy_is_named_after_the_picture_as_it_is_now() {
        let root = folder("small");
        let picture = root.join("eclipse.png");
        fs::write(&picture, "one").unwrap();
        let first = small(&root, &picture).unwrap();
        assert_eq!(first, small(&root, &picture).unwrap());
        fs::write(&picture, "longer").unwrap();
        assert_ne!(first, small(&root, &picture).unwrap());
        assert_eq!(small(&root, &root.join("none.png")), None);
        fs::remove_dir_all(root).unwrap();
    }
}
