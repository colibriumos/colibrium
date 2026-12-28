//! What the person copied lately: text and pictures, newest first.
//!
//! The desktop's own watcher keeps them, in a folder that is in memory and
//! goes when the person logs out. Nothing is written to a disk. The host of
//! an app that is allowed reads here. No page is given a file: it names one
//! of them by the id the desktop listed.
use serde_json::{Value, json};
use std::{
    env, fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU32, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// The most kept at once.
pub const KEPT: usize = 50;

/// The most one of them may be, and the most all of them together, in
/// bytes. The folder is in memory, and a picture of a large screen is big.
pub const MOST: usize = 64 << 20;
pub const ALL: u64 = 200 << 20;

/// How much of a text the list shows.
const SHOWN: usize = 240;

/// The longer side of a picture's small copy, in pixels.
const SMALL: u32 = 128;

/// Starts the program that holds one of them on the clipboard.
pub const HOLD: &str = "keep";

/// The kinds a text is offered as when it is put back, the first being how
/// it is kept, and the kind a picture is.
pub const TEXT: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "STRING",
    "TEXT",
];
pub const PICTURE: &str = "image/png";

/// A program that keeps passwords marks what it copies with this kind.
/// What carries it is never kept.
pub const SECRET: &str = "x-kde-passwordManagerHint";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Text,
    Picture,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Picture => "picture",
        }
    }
}

/// Which of the kinds something is offered as to read, and what it is
/// then. `None` for what is not kept: a secret, or neither text nor a
/// picture. Text wins where both are offered, as from a table.
pub fn wanted(offered: &[String]) -> Option<(Kind, &'static str)> {
    let has = |kind: &str| offered.iter().any(|offered| offered == kind);
    if has(SECRET) {
        return None;
    }
    let text = TEXT.iter().find(|kind| has(kind));
    text.map(|kind| (Kind::Text, *kind))
        .or_else(|| has(PICTURE).then_some((Kind::Picture, PICTURE)))
}

/// Where this user's copies are kept while they are logged in.
pub fn dir() -> Option<PathBuf> {
    let runtime = env::var_os("XDG_RUNTIME_DIR")?;
    Some(PathBuf::from(runtime).join("clbr-clips"))
}

/// Makes the folder if it is not there. Only this user can look inside.
pub fn ready(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
}

/// An id is digits and dashes, so it is safe as a file name.
pub fn known(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// A text as the list shows it: on one line, and no longer than a row.
fn shown(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(SHOWN).collect()
}

/// How wide and high a PNG says it is.
pub fn measured(png: &[u8]) -> Option<(u32, u32)> {
    let start = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    if start.get(4..8)? != b"IHDR" {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(start.get(at..at + 4)?.try_into().ok()?));
    let (wide, high) = (number(8)?, number(12)?);
    (wide > 0 && high > 0).then_some((wide, high))
}

/// A small copy of a picture, for a row in the list. `None` for one that
/// cannot be read, or is too large to try.
pub fn small(png: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut rows = vec![
        0;
        reader
            .output_buffer_size()
            .filter(|size| *size <= 512 << 20)?
    ];
    let read = reader.next_frame(&mut rows).ok()?;
    let parts = read.color_type.samples();
    let (wide, high) = (read.width as usize, read.height as usize);
    let most = wide.max(high);
    let (to_wide, to_high) = match most <= SMALL as usize {
        true => (wide, high),
        false => (
            (wide * SMALL as usize / most).max(1),
            (high * SMALL as usize / most).max(1),
        ),
    };
    // Each small pixel is the mean of the block it stands for. A part that
    // lets the desktop through is laid on the desktop's dark ground.
    let ground = [26u32, 26, 30];
    let mut copy = Vec::with_capacity(to_wide * to_high * 3);
    for y in 0..to_high {
        let (top, bottom) = (
            y * high / to_high,
            ((y + 1) * high / to_high).max(y * high / to_high + 1),
        );
        for x in 0..to_wide {
            let (left, right) = (
                x * wide / to_wide,
                ((x + 1) * wide / to_wide).max(x * wide / to_wide + 1),
            );
            let mut sum = [0u32; 3];
            for row in top..bottom {
                let line = &rows[row * read.line_size..];
                for pixel in line[left * parts..right * parts].chunks_exact(parts) {
                    let (colour, solid) = match parts {
                        1 => ([pixel[0]; 3], 255),
                        2 => ([pixel[0]; 3], pixel[1]),
                        3 => ([pixel[0], pixel[1], pixel[2]], 255),
                        _ => ([pixel[0], pixel[1], pixel[2]], pixel[3]),
                    };
                    let solid = u32::from(solid);
                    for part in 0..3 {
                        sum[part] +=
                            (u32::from(colour[part]) * solid + ground[part] * (255 - solid)) / 255;
                    }
                }
            }
            let count = ((bottom - top) * (right - left)) as u32;
            copy.extend(sum.map(|sum| (sum / count) as u8));
        }
    }
    crate::shot::png(&copy, to_wide as u32, to_high as u32)
}

/// Everything kept, oldest first: each id with what is said about it.
fn kept(dir: &Path) -> Vec<(String, Value)> {
    let mut clips: Vec<(String, Value)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json").filter(|id| known(id))?;
            let said = serde_json::from_str(&fs::read_to_string(entry.path()).ok()?).ok()?;
            Some((id.to_owned(), said))
        })
        .collect();
    // An id starts with when it was made, so ids sort by age.
    clips.sort_by(|a, b| a.0.cmp(&b.0));
    clips
}

fn data(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.data"))
}

fn small_of(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.small"))
}

/// Takes one away for good. `false` when there is none of that id.
pub fn forget(dir: &Path, id: &str) -> bool {
    if !known(id) {
        return false;
    }
    // What says it is there goes first, so nothing lists half of one.
    let gone = fs::remove_file(dir.join(format!("{id}.json"))).is_ok();
    let _ = fs::remove_file(data(dir, id));
    let _ = fs::remove_file(small_of(dir, id));
    gone
}

/// Keeps what was just copied, as the newest. The same thing copied again
/// moves to the front and is not kept twice. `None` for what is not worth
/// keeping: nothing, only spaces, too much, or not a picture after all.
pub fn add(dir: &Path, kind: Kind, bytes: &[u8]) -> io::Result<Option<String>> {
    if bytes.is_empty() || bytes.len() > MOST {
        return Ok(None);
    }
    let mut said = json!({ "kind": kind.name(), "size": bytes.len() });
    match kind {
        Kind::Text => {
            let text = shown(&String::from_utf8_lossy(bytes));
            if text.is_empty() {
                return Ok(None);
            }
            said["text"] = text.into();
        }
        Kind::Picture => {
            let Some((wide, high)) = measured(bytes) else {
                return Ok(None);
            };
            (said["width"], said["height"]) = (wide.into(), high.into());
        }
    }
    ready(dir)?;
    let before = kept(dir);
    let same = |(id, was): &&(String, Value)| {
        was["kind"] == said["kind"]
            && was["size"] == said["size"]
            && fs::read(data(dir, id)).is_ok_and(|was| was == bytes)
    };
    for (id, _) in before.iter().filter(same) {
        forget(dir, id);
    }
    static MADE: AtomicU32 = AtomicU32::new(0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = now.map_or(0, |now| now.as_millis() as u64);
    let id = format!("{time:013}-{:06}", MADE.fetch_add(1, Ordering::Relaxed));
    said["time"] = time.into();
    fs::write(data(dir, &id), bytes)?;
    if kind == Kind::Picture
        && let Some(copy) = small(bytes)
    {
        fs::write(small_of(dir, &id), copy)?;
        said["small"] = true.into();
    }
    // What says it is there is written last, whole, under its final name.
    let draft = dir.join(format!(".{id}"));
    fs::write(&draft, said.to_string())?;
    fs::rename(draft, dir.join(format!("{id}.json")))?;
    // The oldest go, until there are few enough and they are small enough.
    let mut all = kept(dir);
    let size = |all: &[(String, Value)]| {
        all.iter()
            .filter_map(|(_, said)| said["size"].as_u64())
            .sum::<u64>()
    };
    while all.len() > 1 && (all.len() > KEPT || size(&all) > ALL) {
        forget(dir, &all.remove(0).0);
    }
    Ok(Some(id))
}

/// Everything kept, newest first: [{ id, kind, text, time, size }] for a
/// text and [{ id, kind, width, height, time, size, picture }] for a
/// picture, where `picture` is where its small copy is read.
pub fn list(dir: &Path, under: &str) -> Value {
    let mut clips = kept(dir);
    clips.reverse();
    let listed = clips.into_iter().map(|(id, mut said)| {
        if said["small"] == true {
            said["picture"] = format!("{under}{id}").into();
        }
        if let Some(said) = said.as_object_mut() {
            said.remove("small");
        }
        said["id"] = id.into();
        said
    });
    listed.collect()
}

/// The small copy of one picture.
pub fn picture(dir: &Path, id: &str) -> Option<Vec<u8>> {
    known(id).then(|| fs::read(small_of(dir, id)).ok())?
}

/// Puts one of them back on the clipboard, by starting the small program
/// that holds it there, in a service of its own. `home` is where the
/// desktop's programs are.
pub fn hold(dir: &Path, id: &str, home: &Path) -> Result<(), &'static str> {
    let none = "That is no longer among what you copied.";
    if !known(id) {
        return Err(none);
    }
    let said = kept(dir)
        .into_iter()
        .find(|(known, _)| known == id)
        .ok_or(none)?
        .1;
    let kinds = match said["kind"].as_str() {
        Some("picture") => PICTURE.to_owned(),
        _ => TEXT.join(","),
    };
    let failed = "It could not be put back on the clipboard.";
    let started = Command::new("systemd-run")
        .args(["--user", "--collect", "-q", "-E", "WAYLAND_DISPLAY"])
        // It says when the compositor has it, and this waits for that.
        .args(["-p", "Type=notify", "-p", "TimeoutStartSec=5"])
        .arg(home.join(HOLD))
        .arg(kinds)
        .arg(data(dir, id))
        .status()
        .map_err(|_| failed)?;
    started.success().then_some(()).ok_or(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("clbr-clips-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn offered(kinds: &[&str]) -> Vec<String> {
        kinds.iter().map(|kind| (*kind).to_owned()).collect()
    }

    #[test]
    fn a_secret_is_never_wanted() {
        let text = offered(&["text/plain", "text/plain;charset=utf-8", "UTF8_STRING"]);
        assert_eq!(
            wanted(&text),
            Some((Kind::Text, "text/plain;charset=utf-8"))
        );
        let secret = offered(&["text/plain;charset=utf-8", SECRET]);
        assert_eq!(wanted(&secret), None);
        let picture = offered(&["text/html", "image/png", "image/bmp"]);
        assert_eq!(wanted(&picture), Some((Kind::Picture, "image/png")));
        // From a table: its text, not its picture.
        let both = offered(&["image/png", "text/plain"]);
        assert_eq!(wanted(&both), Some((Kind::Text, "text/plain")));
        assert_eq!(wanted(&offered(&["text/uri-list", "image/jpeg"])), None);
        assert_eq!(wanted(&[]), None);
    }

    #[test]
    fn keeps_the_newest_first_and_nothing_twice() {
        let dir = folder("order");
        let one = add(&dir, Kind::Text, b"one").unwrap().unwrap();
        let two = add(&dir, Kind::Text, b"  two\n\tlines  ").unwrap().unwrap();
        let listed = list(&dir, "/clip/");
        assert_eq!(listed[0]["id"], two.as_str());
        assert_eq!(listed[0]["text"], "two lines");
        assert_eq!(listed[0]["kind"], "text");
        assert_eq!(listed[1]["id"], one.as_str());
        assert!(listed[0]["time"].as_u64().unwrap() > 0);
        // Copied again, the first moves to the front.
        let again = add(&dir, Kind::Text, b"one").unwrap().unwrap();
        let listed = list(&dir, "/clip/");
        assert_eq!(listed.as_array().unwrap().len(), 2);
        assert_eq!(listed[0]["id"], again.as_str());
        assert!(!data(&dir, &one).exists());
        // What is put back is the bytes that were copied, spaces and all.
        assert_eq!(fs::read(data(&dir, &two)).unwrap(), b"  two\n\tlines  ");
        let mode = fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keeps_nothing_empty_and_nothing_that_is_not_a_picture() {
        let dir = folder("empty");
        assert_eq!(add(&dir, Kind::Text, b"").unwrap(), None);
        assert_eq!(add(&dir, Kind::Text, b" \n\t ").unwrap(), None);
        assert_eq!(add(&dir, Kind::Picture, b"not a picture").unwrap(), None);
        assert_eq!(list(&dir, "/clip/"), json!([]));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keeps_no_more_than_fifty() {
        let dir = folder("many");
        for number in 0..KEPT + 3 {
            add(&dir, Kind::Text, format!("copy {number}").as_bytes()).unwrap();
        }
        let listed = list(&dir, "/clip/");
        let listed = listed.as_array().unwrap();
        assert_eq!(listed.len(), KEPT);
        assert_eq!(listed[0]["text"], format!("copy {}", KEPT + 2));
        assert_eq!(listed[KEPT - 1]["text"], "copy 3");
        // Three files went with each: nothing is left of the oldest.
        assert_eq!(fs::read_dir(&dir).unwrap().count(), KEPT * 2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_picture_is_measured_and_given_a_small_copy() {
        let dir = folder("picture");
        // 300 by 100, half of it see-through.
        let rows: Vec<u8> = (0..300 * 100)
            .flat_map(|n| [200, 40, 40, if n % 300 < 150 { 255 } else { 0 }])
            .collect();
        let mut file = Vec::new();
        let mut packer = png::Encoder::new(&mut file, 300, 100);
        packer.set_color(png::ColorType::Rgba);
        let mut writer = packer.write_header().unwrap();
        writer.write_image_data(&rows).unwrap();
        writer.finish().unwrap();
        assert_eq!(measured(&file), Some((300, 100)));
        assert_eq!(measured(b"\x89PNG\r\n\x1a\nshort"), None);

        let id = add(&dir, Kind::Picture, &file).unwrap().unwrap();
        let listed = list(&dir, "/clip/");
        assert_eq!(listed[0]["kind"], "picture");
        assert_eq!(
            (listed[0]["width"].as_u64(), listed[0]["height"].as_u64()),
            (Some(300), Some(100))
        );
        assert_eq!(listed[0]["picture"], format!("/clip/{id}"));
        assert_eq!(listed[0].get("small"), None);
        let copy = picture(&dir, &id).unwrap();
        assert_eq!(measured(&copy), Some((128, 42)));
        // The see-through half is the desktop's ground, the other the picture's red.
        let mut reader = png::Decoder::new(io::Cursor::new(copy))
            .read_info()
            .unwrap();
        let mut small = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut small).unwrap();
        assert_eq!(small[..3], [200, 40, 40]);
        assert_eq!(small[127 * 3..128 * 3], [26, 26, 30]);
        // No name reaches outside the folder.
        assert_eq!(picture(&dir, "../../etc/passwd"), None);
        assert!(forget(&dir, &id));
        assert!(!forget(&dir, &id));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn puts_back_only_what_is_kept() {
        let dir = folder("hold");
        let home = Path::new("/nonexistent");
        assert!(hold(&dir, "../x", home).is_err());
        assert!(hold(&dir, "0000000000001-000000", home).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
