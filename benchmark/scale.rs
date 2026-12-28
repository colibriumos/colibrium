//! A separate executable so the benchmark never changes the deployed wallpaper.
use colibrium::surface;
use gtk::{gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use webkit6::{NetworkSession, WebView, prelude::*};

const UI: &str = include_str!("panel.js");
const STYLE: &str = include_str!("panel.css");

fn geometry(index: usize) -> (i32, i32, i32, i32) {
    match index {
        0 => (0, 0, 3840, 64),
        1 => (1640, 2012, 560, 100),
        2 => (3260, 112, 532, 116),
        i => (
            if i < 8 { 48 } else { 3432 },
            304 + ((i as i32 - 3) % 5) * 216,
            360,
            176,
        ),
    }
}

fn panel(app: &gtk::Application, index: usize) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .build();
    window.init_layer_shell();
    window.set_layer(Layer::Top);
    window.set_namespace(Some(&format!("clbr-test-{index}")));
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(-1);
    let (x, y, w, h) = geometry(index);
    window.set_anchor(Edge::Top, true);
    window.set_anchor(Edge::Left, true);
    window.set_margin(Edge::Top, y);
    window.set_margin(Edge::Left, x);
    window.set_default_size(w, h);
    window
}

fn show(window: &gtk::ApplicationWindow, view: &WebView, html: &str) {
    view.connect_title_notify(|v| {
        if let Some(t) = v.title() {
            eprintln!("bench {t}");
        }
    });
    view.load_html(html, None);
    surface::present(window, view);
}

fn run(app: &gtk::Application) {
    let case = std::env::var("CLBR_CASE").unwrap();
    let (inline, separate, share) = match case.as_str() {
        "base" | "parallax" => (0, 0, false),
        "inline3" => (3, 0, false),
        "inline13" => (13, 0, false),
        "bar" => (0, 1, false),
        "three" => (0, 3, false),
        "hybrid" => (10, 3, false),
        "grouped" => (10, 3, true),
        "still" => (0, 3, true),
        "related" => (0, 13, true),
        "separate" => (0, 13, false),
        _ => panic!("Unknown test {case}"),
    };
    let rects = (0..13)
        .map(|i| {
            let (x, y, w, h) = geometry(i);
            [x, y, w, h]
        })
        .collect::<Vec<_>>();
    let ui = format!("const geometry={rects:?};{UI}");
    let session = NetworkSession::new_ephemeral();
    let root = surface::web_view(&session, None);
    let mut css = include_str!("../web/sky.css").to_owned();
    let mut js = include_str!("../web/sky.js").to_owned();
    if inline > 0 {
        css.push_str(STYLE);
        js.push_str(&ui);
        js.push_str(&format!("drawPanels({separate},{inline},false);"));
    }
    if case == "parallax" {
        js.push_str(include_str!("pointer.js"));
    }
    // A still desktop with a bar, dock and notification, which is what the
    // Omarchy baseline shows. No frame counter, as it keeps the page awake.
    if case == "still" {
        js.push_str("pause(true);");
    } else {
        js.push_str(include_str!("timing.js"));
    }
    let page = surface::bundle(include_str!("../web/index.html"), &css, &js);
    show(&surface::background(app), &root, &page);

    for i in 0..separate {
        let view = surface::web_view(&session, share.then_some(&root));
        let html = format!(
            r#"<!doctype html><meta charset="utf-8"><style>{STYLE}</style>
            <body><script>{ui}
            drawPanels({i},1,true);
            requestAnimationFrame(()=>document.title="panel {i} "+innerWidth+"x"+innerHeight);
            </script></body>"#
        );
        show(&panel(app, i), &view, &html);
    }
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("dev.colibrium.Scale")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(run);
    app.run()
}
