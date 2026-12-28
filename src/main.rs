mod scene;

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

// Linux virtual console modes from <linux/kd.h>.
const KDSETMODE: libc::c_ulong = 0x4b3a;
const KD_TEXT: libc::c_int = 0;
const KD_GRAPHICS: libc::c_int = 1;

struct Console(libc::termios);

impl Console {
    fn enter() -> io::Result<Self> {
        // SAFETY: fd 0 is the console supplied by openvt. tcgetattr initializes
        // the struct on success, and all termios pointers stay valid here.
        unsafe {
            let mut saved = std::mem::MaybeUninit::uninit();
            if libc::tcgetattr(0, saved.as_mut_ptr()) < 0 {
                return Err(io::Error::last_os_error());
            }
            let guard = Self(saved.assume_init());
            let mut raw = guard.0;
            libc::cfmakeraw(&mut raw);
            if libc::tcsetattr(0, libc::TCSAFLUSH, &raw) < 0
                || libc::ioctl(0, KDSETMODE, KD_GRAPHICS) < 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(guard)
        }
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: restore the same console and saved attributes from enter().
        unsafe {
            libc::ioctl(0, KDSETMODE, KD_TEXT);
            libc::tcsetattr(0, libc::TCSAFLUSH, &self.0);
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let info = Path::new("/sys/class/graphics/fb0");
    let size = fs::read_to_string(info.join("virtual_size"))?;
    let (w, h) = size
        .trim()
        .split_once(',')
        .ok_or("invalid framebuffer size")?;
    let (width, height) = (w.parse::<usize>()?, h.parse::<usize>()?);
    let stride: usize = fs::read_to_string(info.join("stride"))?.trim().parse()?;
    if fs::read_to_string(info.join("bits_per_pixel"))?.trim() != "32"
        || fs::read_to_string(info.join("pan"))?.trim() != "0,0"
        || stride < width * 4
    {
        return Err("expected an unpanned 32-bit XRGB framebuffer".into());
    }

    let mut fb = OpenOptions::new().read(true).write(true).open("/dev/fb0")?;
    let frame = scene::draw(width, height, stride);
    let _console = Console::enter()?;
    fb.write_all(&frame)?;

    // Check the actual framebuffer once, then sleep until a key arrives.
    let mut row = vec![0; stride];
    for (y, expected) in frame.chunks_exact(stride).enumerate() {
        fb.read_exact_at(&mut row, (y * stride) as u64)?;
        if row != expected {
            return Err(format!("framebuffer mismatch at row {y}").into());
        }
    }
    eprintln!("Displayed and verified {width}x{height} on /dev/fb0. Esc or Q exits.");
    drop(frame);

    let mut key = [0];
    loop {
        io::stdin().read_exact(&mut key)?;
        if matches!(key[0], 27 | b'q' | b'Q' | 3) {
            return Ok(());
        }
    }
}
