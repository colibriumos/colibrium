//! A picture of part of the screen: what the person drags across.
//!
//! The desktop's own program takes it. The whole screen is read once, as it
//! was when the keys were pressed, and shown again dimmed, so what is chosen
//! is what was there. No app and no program held apart can read the screen.
use std::{
    env, fs, io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
};

/// A drag shorter than this, either way, chooses nothing. It is in the
/// screen's own units, the ones a page calls pixels.
pub const LEAST: f64 = 4.0;

/// The screen as it was read: rows of red, green and blue.
#[derive(Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// A part of a picture, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// One word of a picture's heading, and what follows it.
fn word(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let start = bytes.iter().position(|byte| !byte.is_ascii_whitespace())?;
    let rest = &bytes[start..];
    let end = rest.iter().position(u8::is_ascii_whitespace)?;
    Some((&rest[..end], &rest[end..]))
}

/// Reads a picture in the plain form the capture gives: the letters P6, how
/// wide, how high, the most a colour can be, then the rows.
pub fn read(ppm: &[u8]) -> Option<Picture> {
    let number = |word: &[u8]| std::str::from_utf8(word).ok()?.parse::<u32>().ok();
    let (kind, rest) = word(ppm)?;
    let (width, rest) = word(rest)?;
    let (height, rest) = word(rest)?;
    let (most, rest) = word(rest)?;
    let (width, height) = (number(width)?, number(height)?);
    if kind != b"P6" || number(most)? != 255 || width == 0 || height == 0 {
        return None;
    }
    // One byte of white space ends the heading.
    let pixels = rest.get(1..)?;
    let length = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(3)?;
    (pixels.len() == length).then(|| Picture {
        width,
        height,
        pixels: pixels.to_vec(),
    })
}

impl Picture {
    /// All of it.
    pub fn whole(&self) -> Area {
        Area {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        }
    }

    /// The part between two corners of a drag. The corners are where the
    /// pointer was on a screen shown `shown` wide and high. `None` for a
    /// drag too short to mean anything.
    pub fn area(&self, from: (f64, f64), to: (f64, f64), shown: (f64, f64)) -> Option<Area> {
        if shown.0 <= 0.0 || shown.1 <= 0.0 {
            return None;
        }
        let side = |a: f64, b: f64, shown: f64, pixels: u32| {
            let (low, high) = (a.min(b).clamp(0.0, shown), a.max(b).clamp(0.0, shown));
            if high - low < LEAST {
                return None;
            }
            let each = f64::from(pixels) / shown;
            let start = (low * each).round() as u32;
            let end = ((high * each).round() as u32).min(pixels);
            (end > start).then_some((start, end - start))
        };
        let (x, width) = side(from.0, to.0, shown.0, self.width)?;
        let (y, height) = side(from.1, to.1, shown.1, self.height)?;
        Some(Area {
            x,
            y,
            width,
            height,
        })
    }

    /// The rows of one part.
    pub fn cut(&self, area: Area) -> Vec<u8> {
        let row = self.width as usize * 3;
        let (left, wide) = (area.x as usize * 3, area.width as usize * 3);
        let rows = self.pixels.chunks_exact(row);
        let rows = rows.skip(area.y as usize).take(area.height as usize);
        rows.flat_map(|row| &row[left..left + wide])
            .copied()
            .collect()
    }
}

/// Packs rows of red, green and blue as a PNG file. It is packed fast
/// rather than small: the person waits for it before they can paste.
pub fn png(rows: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    let mut packer = png::Encoder::new(&mut file, width, height);
    packer.set_color(png::ColorType::Rgb);
    packer.set_depth(png::BitDepth::Eight);
    packer.set_compression(png::Compression::Fast);
    let mut writer = packer.write_header().ok()?;
    writer.write_image_data(rows).ok()?;
    writer.finish().ok()?;
    Some(file)
}

/// How large a part is, as the person reads it while dragging.
pub fn size(area: Area) -> String {
    format!("{} × {}", area.width, area.height)
}

/// The folder the pictures are kept in.
pub fn folder(pictures: Option<PathBuf>) -> Option<PathBuf> {
    let pictures = pictures.or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join("Pictures")));
    Some(pictures?.join("Screenshots"))
}

/// A name no picture has yet. `when` is the day and the time.
pub fn name(when: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("Screenshot {when}.png");
    if !taken(&first) {
        return first;
    }
    let numbered = |number: u32| format!("Screenshot {when} {number}.png");
    (2..).map(numbered).find(|name| !taken(name)).unwrap()
}

/// Keeps a picture in `folder`, which is made if it is not there. The file
/// appears whole, under its own name.
pub fn keep(folder: &Path, when: &str, png: &[u8]) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name = name(when, |name| folder.join(name).exists());
    let draft = folder.join(format!(".{name}.part"));
    fs::write(&draft, png)?;
    let kept = folder.join(name);
    fs::rename(&draft, &kept)
        .inspect_err(|_| {
            let _ = fs::remove_file(&draft);
        })
        .map(|()| kept)
}

/// Held while the person chooses, so the keys pressed twice show one
/// screen to choose on. `None` when another is choosing already.
pub fn alone() -> Option<fs::File> {
    let run = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let held = fs::File::create(run.join("clbr-shot.lock")).ok()?;
    // SAFETY: the descriptor is open for as long as `held` lives.
    let taken = unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    (taken == 0).then_some(held)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Picture {
        let pixels = (0..width * height * 3).map(|n| (n % 251) as u8).collect();
        Picture {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn reads_a_picture_and_nothing_cut_short() {
        let mut ppm = b"P6\n2 1\n255\n".to_vec();
        ppm.extend([1, 2, 3, 4, 5, 6]);
        let read_whole = read(&ppm).unwrap();
        assert_eq!((read_whole.width, read_whole.height), (2, 1));
        assert_eq!(read_whole.pixels, [1, 2, 3, 4, 5, 6]);
        assert_eq!(read(&ppm[..ppm.len() - 1]), None);
        assert_eq!(read(b"P5\n2 1\n255\n123456"), None);
        assert_eq!(read(b"P6\n2 1\n65535\n123456"), None);
        assert_eq!(read(b"P6\n0 1\n255\n"), None);
        assert_eq!(read(b"P6\n4294967295 4294967295\n255\n1"), None);
        assert_eq!(read(b""), None);
    }

    #[test]
    fn a_drag_becomes_the_pictures_own_pixels() {
        // A screen shown 2560 wide holds 3840 pixels: each unit is one and a half.
        let screen = picture(3840, 2160);
        let shown = (2560.0, 1440.0);
        let area = screen.area((100.0, 200.0), (300.0, 260.0), shown).unwrap();
        assert_eq!(
            (area.x, area.y, area.width, area.height),
            (150, 300, 300, 90)
        );
        // Dragged up and to the left, it is the same part.
        let back = screen.area((300.0, 260.0), (100.0, 200.0), shown).unwrap();
        assert_eq!(back, area);
        // Past the edge, it ends at the edge.
        let over = screen
            .area((2500.0, 1400.0), (9000.0, 9000.0), shown)
            .unwrap();
        assert_eq!((over.x + over.width, over.y + over.height), (3840, 2160));
        let before = screen.area((-50.0, -50.0), (10.0, 10.0), shown).unwrap();
        assert_eq!(
            (before.x, before.y, before.width, before.height),
            (0, 0, 15, 15)
        );
    }

    #[test]
    fn a_press_without_a_drag_chooses_nothing() {
        let screen = picture(3840, 2160);
        let shown = (2560.0, 1440.0);
        assert_eq!(screen.area((10.0, 10.0), (10.0, 10.0), shown), None);
        assert_eq!(screen.area((10.0, 10.0), (13.0, 400.0), shown), None);
        assert_eq!(screen.area((10.0, 10.0), (400.0, 12.0), shown), None);
        assert_eq!(screen.area((10.0, 10.0), (400.0, 400.0), (0.0, 0.0)), None);
    }

    #[test]
    fn cuts_the_rows_of_one_part() {
        let screen = Picture {
            width: 3,
            height: 2,
            pixels: (0..18).collect(),
        };
        let part = Area {
            x: 1,
            y: 1,
            width: 2,
            height: 1,
        };
        assert_eq!(screen.cut(part), [12, 13, 14, 15, 16, 17]);
        assert_eq!(screen.cut(screen.whole()), screen.pixels);
        assert_eq!(size(part), "2 × 1");
    }

    #[test]
    fn a_packed_picture_opens_as_the_same_rows() {
        let screen = picture(37, 11);
        let file = png(&screen.pixels, 37, 11).unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(file))
            .read_info()
            .unwrap();
        let mut rows = vec![0; reader.output_buffer_size().unwrap()];
        let read_as = reader.next_frame(&mut rows).unwrap();
        assert_eq!((read_as.width, read_as.height), (37, 11));
        assert_eq!(read_as.color_type, png::ColorType::Rgb);
        assert_eq!(rows, screen.pixels);
        // Rows that are not a whole picture are not packed.
        assert_eq!(png(&screen.pixels[1..], 37, 11), None);
    }

    #[test]
    fn a_picture_never_takes_the_name_of_another() {
        let folder = env::temp_dir().join(format!("clbr-shot-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let when = "2026-12-28 at 14.03.22";
        let first = keep(&folder, when, b"one").unwrap();
        let second = keep(&folder, when, b"two").unwrap();
        let third = keep(&folder, when, b"three").unwrap();
        assert_eq!(
            first.file_name().unwrap(),
            "Screenshot 2026-12-28 at 14.03.22.png"
        );
        assert_eq!(
            second.file_name().unwrap(),
            "Screenshot 2026-12-28 at 14.03.22 2.png"
        );
        assert_eq!(
            third.file_name().unwrap(),
            "Screenshot 2026-12-28 at 14.03.22 3.png"
        );
        assert_eq!(fs::read(&first).unwrap(), b"one");
        assert_eq!(fs::read(&second).unwrap(), b"two");
        // Nothing half written is left behind.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn pictures_go_under_the_persons_pictures() {
        let given = folder(Some(PathBuf::from("/home/someone/Bilder"))).unwrap();
        assert_eq!(given, Path::new("/home/someone/Bilder/Screenshots"));
    }
}
