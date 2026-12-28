use colibrium::{hyprland, surface};
use gtk::{gio, glib, prelude::*};
use std::{cell::Cell, fs, path::Path, rc::Rc};
use webkit6::{LoadEvent, NetworkSession, WebView, prelude::*};

/// The wallpaper holds still once windows hide this much of the screen.
const COVERED: f64 = 0.5;

fn page(dir: &Path) -> std::io::Result<String> {
    let html = fs::read_to_string(dir.join("index.html"))?;
    let css = fs::read_to_string(dir.join("sky.css"))?;
    let js = fs::read_to_string(dir.join("sky.js"))?;
    Ok(surface::bundle(&html, &css, &js))
}

fn reload(view: &WebView, dir: &Path) {
    match page(dir) {
        Ok(html) => view.load_html(&html, None),
        Err(err) => eprintln!("Keeping current page: {err}"),
    }
}

fn watch(view: &WebView) -> gio::FileMonitor {
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .join("web");
    reload(view, &dir);
    let view = view.downgrade();
    surface::watch(&dir.clone(), move || {
        if let Some(view) = view.upgrade() {
            reload(&view, &dir);
        }
    })
}

/// Tells the page when windows cover the screen, so it can stop drawing.
/// The page gets one event and no way to ask about windows itself.
fn rest_when_covered(window: &gtk::ApplicationWindow, view: &WebView) {
    let covered = Rc::new(Cell::new(false));
    let tell = |view: &WebView, covered: bool| {
        let script = format!("dispatchEvent(new CustomEvent('covered', {{ detail: {covered} }}))");
        view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
    };
    // A reloaded page starts out uncovered.
    view.connect_load_changed({
        let covered = covered.clone();
        move |view, event| {
            if event == LoadEvent::Finished {
                tell(view, covered.get());
            }
        }
    });
    let output = {
        let window = window.downgrade();
        move || {
            let surface = window.upgrade()?.surface()?;
            let monitor = surface.display().monitor_at_surface(&surface)?;
            monitor.connector().map(Into::into)
        }
    };
    let view = view.downgrade();
    hyprland::watch(output, move |share| {
        let now = share >= COVERED;
        if covered.replace(now) != now
            && let Some(view) = view.upgrade()
        {
            eprintln!("wallpaper: windows cover {:.0}%", share * 100.0);
            tell(&view, now);
        }
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("dev.colibrium.Wallpaper")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(|app| {
        assert!(
            gtk4_layer_shell::is_supported(),
            "Wayland layer shell required"
        );
        let window = surface::background(app);
        let view = surface::web_view(&NetworkSession::new_ephemeral(), None);
        view.connect_title_notify(|view| {
            if let Some(title) = view.title() {
                eprintln!(
                    "wallpaper: {:?}",
                    title.chars().take(180).collect::<String>()
                );
            }
        });
        let monitor = watch(&view);
        window.connect_destroy(move |_| {
            monitor.cancel();
        });
        surface::present(&window, &view);
        rest_when_covered(&window, &view);
    });
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundles_the_whole_wallpaper_without_file_urls() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
        let html = page(&dir).unwrap();
        for file in ["sky.js", "sky.css"] {
            let source = fs::read_to_string(dir.join(file)).unwrap();
            assert!(!source.trim().is_empty());
            assert!(html.contains(&source));
        }
        for marker in ["/*script*/", "/*style*/", "file://"] {
            assert!(!html.contains(marker));
        }
    }
}
