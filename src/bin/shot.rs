//! Takes a picture of part of the screen.
//!
//! `shot` reads the screen once, shows it again dimmed over everything, and
//! keeps the part the person drags across: on the clipboard, and as a file
//! in their pictures. Enter keeps the whole screen. Escape, or the other
//! button, keeps nothing. After that it becomes `keep`, a small program
//! that holds the picture on the clipboard until something else is copied.
use colibrium::{
    hyprland, look, notes,
    shot::{self, Area, Picture},
};
use gtk::{gdk, gio, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    env,
    ffi::CString,
    fs,
    io::{self, Read, Write},
    os::{fd::FromRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    rc::Rc,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// How dark everything outside the chosen part is.
const DIM: f32 = 0.42;

/// How long the screen may take to be read.
const PATIENCE: Duration = Duration::from_secs(3);

/// What the person reads before they drag.
const HINT: &str =
    "Drag across what you want a picture of. Enter takes the whole screen. Escape cancels.";

/// The name notices are shown under.
const NAME: &str = "Screenshot";

/// A drag: where it began, and where the pointer is.
type Drag = ((f64, f64), (f64, f64));

/// The colours and the corner of the two labels, from the person's theme.
#[derive(Clone, Copy)]
pub struct Look {
    ground: gdk::RGBA,
    ink: gdk::RGBA,
    line: gdk::RGBA,
    round: f32,
}

fn shade(look::Colour(red, green, blue, _): look::Colour, solid: f32) -> gdk::RGBA {
    let part = |part: u8| f32::from(part) / 255.0;
    gdk::RGBA::new(part(red), part(green), part(blue), solid)
}

mod drawn {
    use super::*;

    /// The screen as it was, dimmed outside the part being chosen.
    #[derive(Default)]
    pub struct Sheet {
        pub screen: RefCell<Option<gdk::Texture>>,
        pub picture: RefCell<Option<Rc<Picture>>>,
        pub drag: Cell<Option<Drag>>,
        pub look: Cell<Option<Look>>,
        /// Called once, when the first frame is drawn.
        pub first: RefCell<Option<Box<dyn FnOnce()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sheet {
        const NAME: &'static str = "ClbrShotSheet";
        type Type = super::Sheet;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Sheet {}

    impl Sheet {
        /// A label on a small dark plate, so it reads over anything.
        /// `place` is given the label's width and height and says where
        /// its top left corner goes.
        fn say(
            &self,
            snapshot: &gtk::Snapshot,
            text: &str,
            place: impl Fn(f32, f32) -> (f32, f32),
        ) {
            let Some(look) = self.look.get() else { return };
            let words = self.obj().create_pango_layout(Some(text));
            let (wide, high) = words.pixel_size();
            let (wide, high) = (wide as f32 + 24.0, high as f32 + 14.0);
            let (x, y) = place(wide, high);
            let plate = graphene::Rect::new(x.round(), y.round(), wide, high);
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(plate, look.round));
            snapshot.append_color(&look.ground, &plate);
            snapshot.pop();
            snapshot.save();
            snapshot.translate(&graphene::Point::new(x.round() + 12.0, y.round() + 7.0));
            snapshot.append_layout(&words, &look.ink);
            snapshot.restore();
        }
    }

    impl WidgetImpl for Sheet {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let sheet = self.obj();
            let (wide, high) = (sheet.width() as f32, sheet.height() as f32);
            let all = graphene::Rect::new(0.0, 0.0, wide, high);
            if let Some(screen) = self.screen.borrow().as_ref() {
                // Each of the picture's pixels lands on one of the screen's.
                snapshot.append_scaled_texture(screen, gsk::ScalingFilter::Nearest, &all);
            }
            if let Some(first) = self.first.take() {
                first();
            }
            let dim = gdk::RGBA::new(0.0, 0.0, 0.0, DIM);
            let Some((from, to)) = self.drag.get() else {
                snapshot.append_color(&dim, &all);
                self.say(snapshot, HINT, |w, h| ((wide - w) / 2.0, high - h - 72.0));
                return;
            };
            let within = |at: f64, most: f32| (at as f32).clamp(0.0, most).round();
            let (left, right) = (
                within(from.0.min(to.0), wide),
                within(from.0.max(to.0), wide),
            );
            let (top, bottom) = (
                within(from.1.min(to.1), high),
                within(from.1.max(to.1), high),
            );
            let rect =
                |x: f32, y: f32, w: f32, h: f32| graphene::Rect::new(x, y, w.max(0.0), h.max(0.0));
            for outside in [
                rect(0.0, 0.0, wide, top),
                rect(0.0, bottom, wide, high - bottom),
                rect(0.0, top, left, bottom - top),
                rect(right, top, wide - right, bottom - top),
            ] {
                snapshot.append_color(&dim, &outside);
            }
            let Some(look) = self.look.get() else { return };
            // A hairline round the part, outside it.
            for edge in [
                rect(left - 1.0, top - 1.0, right - left + 2.0, 1.0),
                rect(left - 1.0, bottom, right - left + 2.0, 1.0),
                rect(left - 1.0, top, 1.0, bottom - top),
                rect(right, top, 1.0, bottom - top),
            ] {
                snapshot.append_color(&look.line, &edge);
            }
            let picture = self.picture.borrow();
            let shown = (f64::from(wide), f64::from(high));
            let chosen = picture
                .as_ref()
                .and_then(|picture| picture.area(from, to, shown));
            if let Some(area) = chosen {
                // Under the corner, or above it where the screen ends.
                self.say(snapshot, &shot::size(area), |w, h| {
                    let under = bottom + 10.0;
                    let y = if under + h > high {
                        bottom - h - 10.0
                    } else {
                        under
                    };
                    ((right - w).max(left).min(wide - w).max(0.0), y)
                });
            }
        }
    }
}

glib::wrapper! {
    pub struct Sheet(ObjectSubclass<drawn::Sheet>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Sheet {
    fn drag(&self, drag: Option<Drag>) {
        self.imp().drag.set(drag);
        self.queue_draw();
    }
}

/// The screen being read by the capture program, and that program.
struct Reading {
    grim: Child,
    read: mpsc::Receiver<Vec<u8>>,
}

/// Starts reading one monitor, or all of them when none is named. The
/// picture comes plain, not packed: packing a large screen takes longer
/// than the person should wait for the screen to dim.
fn capture(output: Option<&str>) -> io::Result<Reading> {
    let mut grim = Command::new("grim");
    grim.args(["-t", "ppm"]);
    if let Some(output) = output {
        grim.args(["-o", output]);
    }
    let mut grim = grim
        .arg("-")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut out = grim.stdout.take().expect("expected the capture's output");
    let (tell, read) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if out.read_to_end(&mut bytes).is_ok() {
            let _ = tell.send(bytes);
        }
    });
    Ok(Reading { grim, read })
}

impl Reading {
    fn picture(mut self) -> Option<Picture> {
        let bytes = self.read.recv_timeout(PATIENCE).ok();
        if bytes.is_none() {
            let _ = self.grim.kill();
        }
        let done = self.grim.wait().ok()?.success();
        shot::read(&bytes?).filter(|_| done)
    }
}

/// The monitor in use, by the name the compositor and the toolkit share.
fn focused() -> Option<String> {
    let monitors: serde_json::Value = serde_json::from_str(&hyprland::monitors()?).ok()?;
    let focused = |monitor: &&serde_json::Value| monitor["focused"].as_bool() == Some(true);
    let monitor = monitors.as_array()?.iter().find(focused)?;
    monitor["name"].as_str().map(str::to_owned)
}

fn monitor(display: &gdk::Display, name: &str) -> Option<gdk::Monitor> {
    let monitors = display.monitors();
    let monitors = monitors.iter::<gdk::Monitor>().flatten();
    monitors
        .into_iter()
        .find(|monitor| monitor.connector().as_deref() == Some(name))
}

/// Tells the person what came of it. Nothing here happens in silence.
fn tell(title: &str, body: &str) {
    let posted = notes::dir().map(|dir| notes::post(&dir, None, NAME, title, body));
    if !matches!(posted, Some(Ok(_))) {
        eprintln!("shot: {title}. {body}");
    }
}

/// A folder as the person knows it: without the way to their home.
fn known(folder: &Path) -> String {
    let home = env::var_os("HOME").map(PathBuf::from);
    let inside = home.and_then(|home| folder.strip_prefix(home).ok().map(Path::to_owned));
    inside.unwrap_or(folder.to_owned()).display().to_string()
}

/// A file that is only in memory, holding `bytes`, which the program this
/// one becomes can still read.
fn passed(bytes: &[u8]) -> io::Result<fs::File> {
    let name = CString::new("clbr-shot").expect("expected a plain name");
    // SAFETY: the name is a string that ends, and the flags ask for nothing
    // that needs more. The descriptor is new and owned by the file below.
    let fd = unsafe { libc::memfd_create(name.as_ptr(), 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was just opened and nothing else holds it.
    let mut file = unsafe { fs::File::from_raw_fd(fd) };
    file.write_all(bytes)?;
    Ok(file)
}

/// Keeps one part: as a file, and on the clipboard. The clipboard needs a
/// program that stays, so this one becomes a small one that does only that.
fn finish(picture: &Picture, area: Area) {
    let Some(png) = shot::png(&picture.cut(area), area.width, area.height) else {
        return tell("No picture was taken", "It could not be packed as a file.");
    };
    let now = glib::DateTime::now_local().and_then(|now| now.format("%Y-%m-%d at %H.%M.%S"));
    let when = now.map_or("now".to_owned(), |when| when.to_string());
    let folder = shot::folder(glib::user_special_dir(glib::UserDirectory::Pictures));
    let kept = match &folder {
        Some(folder) => shot::keep(folder, &when, &png).map(|_| known(folder)),
        None => Err(io::Error::other("there is no folder for pictures")),
    };
    let held = passed(&png);
    match (&kept, &held) {
        (Ok(folder), Ok(_)) => tell("Picture taken", &format!("Copied, and kept in {folder}.")),
        (Ok(folder), Err(_)) => tell(
            "Picture taken, but not copied",
            &format!("It is kept in {folder}. It could not be put on the clipboard."),
        ),
        (Err(why), Ok(_)) => tell(
            "Picture copied, but not kept",
            &format!(
                "It could not be written to your pictures: {why}. Paste it somewhere to keep it."
            ),
        ),
        (Err(why), Err(_)) => tell(
            "No picture was taken",
            &format!("It could not be written to your pictures: {why}."),
        ),
    }
    let keep = env::current_exe().ok();
    let keep = keep.and_then(|this| Some(this.parent()?.join("keep")));
    let (Ok(held), Some(keep)) = (held, keep) else {
        return;
    };
    let failed = Command::new(keep)
        .args(["image/png", "/dev/stdin"])
        .stdin(Stdio::from(held))
        .exec();
    eprintln!("shot: the picture is not on the clipboard: {failed}");
}

fn style(drawn: &look::Drawn) {
    let text = match drawn.text.is_empty() {
        true => "sans-serif",
        false => drawn.text.as_str(),
    };
    let sheet = format!(".clbr-shot {{ font-family: {text}; font-size: 13px; font-weight: 400; }}");
    let style = gtk::CssProvider::new();
    style.load_from_string(&sheet);
    if let Some(display) = gdk::Display::default() {
        let over = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        gtk::style_context_add_provider_for_display(&display, &style, over);
    }
}

fn show(app: &gtk::Application, picture: Rc<Picture>, output: Option<&str>, started: Instant) {
    let drawn = look::worn();
    style(&drawn);
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .build();
    window.init_layer_shell();
    window.set_namespace(Some("clbr-shot"));
    window.set_layer(Layer::Overlay);
    // Over everything, the bar included: the picture is of the whole screen.
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    let display = gtk::prelude::WidgetExt::display(&window);
    if let Some(monitor) = output.and_then(|name| monitor(&display, name)) {
        window.set_monitor(Some(&monitor));
    }

    let sheet: Sheet = glib::Object::new();
    sheet.add_css_class("clbr-shot");
    sheet.set_cursor_from_name(Some("crosshair"));
    let (wide, high) = (picture.width as i32, picture.height as i32);
    let rows = glib::Bytes::from(&picture.pixels[..]);
    let format = gdk::MemoryFormat::R8g8b8;
    let screen = gdk::MemoryTexture::new(wide, high, format, &rows, picture.width as usize * 3);
    let inner = sheet.imp();
    inner.screen.replace(Some(screen.upcast()));
    inner.picture.replace(Some(picture.clone()));
    inner.look.set(Some(Look {
        ground: shade(drawn.ground, 0.86),
        ink: shade(drawn.ink, 1.0),
        line: shade(drawn.accent, 1.0),
        round: drawn.round as f32,
    }));
    inner.first.replace(Some(Box::new(move || {
        eprintln!(
            "shot: drawn {} ms after it started",
            started.elapsed().as_millis()
        );
    })));
    window.set_child(Some(&sheet));

    let take = {
        let (window, picture) = (window.clone(), picture.clone());
        move |area: Area| {
            // The screen comes back first. Packing the picture can wait.
            window.set_visible(false);
            gtk::prelude::WidgetExt::display(&window).flush();
            finish(&picture, area);
            window.close();
        }
    };
    let drag = gtk::GestureDrag::new();
    drag.connect_drag_begin({
        let sheet = sheet.clone();
        move |_, x, y| sheet.drag(Some(((x, y), (x, y))))
    });
    drag.connect_drag_update({
        let sheet = sheet.clone();
        move |drag, x, y| {
            if let Some(from) = drag.start_point() {
                sheet.drag(Some((from, (from.0 + x, from.1 + y))));
            }
        }
    });
    drag.connect_drag_end({
        let (sheet, picture, take) = (sheet.clone(), picture.clone(), take.clone());
        move |drag, x, y| {
            let shown = (f64::from(sheet.width()), f64::from(sheet.height()));
            let from = drag.start_point();
            let area = from.and_then(|from| picture.area(from, (from.0 + x, from.1 + y), shown));
            match area {
                Some(area) => take(area),
                // A press without a drag: the person may choose again.
                None => sheet.drag(None),
            }
        }
    });
    sheet.add_controller(drag);
    let other = gtk::GestureClick::builder().button(3).build();
    other.connect_pressed({
        let window = window.clone();
        move |_, _, _, _| window.close()
    });
    sheet.add_controller(other);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed({
        let window = window.clone();
        move |_, key, _, _| {
            match key {
                gdk::Key::Escape => window.close(),
                gdk::Key::Return | gdk::Key::KP_Enter => take(picture.whole()),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }
    });
    window.add_controller(keys);
    window.present();
}

fn choose() -> glib::ExitCode {
    // Pressed twice, the keys show one screen to choose on.
    let Some(_alone) = shot::alone() else {
        return glib::ExitCode::SUCCESS;
    };
    let started = Instant::now();
    let output = focused();
    // The screen is read while the toolkit starts.
    let reading = RefCell::new(Some(capture(output.as_deref())));
    let app = gtk::Application::builder()
        .application_id("dev.colibrium.Shot")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        let picture = match reading.take() {
            Some(Ok(reading)) => reading.picture(),
            Some(Err(_)) => {
                let body = "The program that reads the screen, grim, is not installed.";
                return tell("No picture was taken", body);
            }
            None => return,
        };
        let Some(picture) = picture else {
            return tell("No picture was taken", "The screen could not be read.");
        };
        eprintln!(
            "shot: screen read {} ms after it started",
            started.elapsed().as_millis()
        );
        show(app, Rc::new(picture), output.as_deref(), started);
    });
    app.run_with_args::<&str>(&[])
}

fn main() -> glib::ExitCode {
    if env::args().len() > 1 {
        eprintln!("shot: it takes no words");
        return glib::ExitCode::FAILURE;
    }
    choose()
}
