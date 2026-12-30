use gtk::{gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    time::Duration,
};
use webkit6::{
    NavigationPolicyDecision, NetworkSession, PolicyDecisionType, UserContentInjectedFrames,
    UserStyleLevel, UserStyleSheet, WebView, prelude::*,
};

const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; \
    base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub fn bundle(html: &str, css: &str, js: &str) -> String {
    html.replace("/*style*/", css).replace("/*script*/", js)
}

pub fn background(app: &gtk::Application) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .build();
    window.init_layer_shell();
    window.set_namespace(Some("clbr-sunset"));
    window.set_layer(Layer::Background);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_exclusive_zone(-1);
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }

    window
}

pub fn settings() -> webkit6::Settings {
    webkit6::Settings::builder()
        .allow_file_access_from_file_urls(false)
        .allow_universal_access_from_file_urls(false)
        .enable_media(false)
        .enable_webgl(false)
        .enable_webrtc(false)
        .build()
}

/// Denies every permission prompt and every navigation `allowed` rejects.
pub fn guard(view: &WebView, allowed: impl Fn(&str) -> bool + 'static) {
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    view.connect_context_menu(|_, _, _| true);
    view.connect_decide_policy(move |_, decision, kind| {
        if kind == PolicyDecisionType::Response {
            return false;
        }
        let uri = decision
            .downcast_ref::<NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action())
            .and_then(|action| action.request())
            .and_then(|r| r.uri());
        if kind == PolicyDecisionType::NavigationAction && uri.is_some_and(|uri| allowed(&uri)) {
            return false;
        }
        decision.ignore();
        true
    });
    view.connect_web_process_terminated(|_, reason| eprintln!("WebKit exited: {reason:?}"));
}

pub fn web_view(session: &NetworkSession, related: Option<&WebView>) -> WebView {
    let builder = WebView::builder();
    let builder = match related {
        Some(parent) => builder.related_view(parent),
        None => builder.network_session(session),
    };
    let view = builder
        .default_content_security_policy(POLICY)
        .settings(&settings())
        .build();
    guard(&view, |uri| uri == "about:blank");
    view
}

/// Returns a trigger that runs `action` once, after triggers stop for `delay`.
pub fn settle(delay: Duration, action: impl Fn() + 'static) -> impl Fn() {
    let pending = Rc::new(RefCell::new(None::<glib::SourceId>));
    let action = Rc::new(action);
    move || {
        if let Some(timer) = pending.take() {
            timer.remove();
        }
        let (action, pending_copy) = (action.clone(), pending.clone());
        pending.replace(Some(glib::timeout_add_local_once(delay, move || {
            pending_copy.take();
            action();
        })));
    }
}

/// Calls `changed` shortly after files in `dir` settle, for live editing.
pub fn watch(dir: &Path, changed: impl Fn() + 'static) -> gio::FileMonitor {
    follow(dir, Duration::from_millis(75), changed)
}

/// Calls `changed` once files in `dir` have been still for `delay`.
pub fn follow(dir: &Path, delay: Duration, changed: impl Fn() + 'static) -> gio::FileMonitor {
    let monitor = gio::File::for_path(dir)
        .monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE)
        .expect("expected a directory to watch");
    let changed = settle(delay, changed);
    monitor.connect_changed(move |_, _, _, _| changed());
    monitor
}

/// The Wayland interface a window uses to say where the compositor should
/// blur behind it. GTK asks through it only for a backdrop-filter, and then
/// blurs the same empty backdrop itself, in pictures the size of the
/// window: 60 MiB for half a 4K screen. A window that has the interface and
/// asks for nothing gets no blur at all. So the host tells GTK to leave the
/// interface alone, and the compositor blurs behind see-through windows by
/// its own rules, at no cost to the app.
const BLUR: &str = "ext_background_effect_manager_v1";

/// Call before GTK starts, and before any other thread does.
pub fn before_start() {
    // SAFETY: the process has one thread, which is this one.
    unsafe { std::env::set_var("GDK_WAYLAND_DISABLE", BLUR) };
}

/// An opaque page tells the compositor nothing behind it needs drawing.
fn offloaded(view: &WebView, opaque: bool) -> gtk::GraphicsOffload {
    let offload = gtk::GraphicsOffload::new(Some(view));
    offload.set_black_background(opaque);
    offload
}

pub fn present(window: &gtk::ApplicationWindow, view: &WebView) {
    window.set_child(Some(&offloaded(view, true)));
    window.present();
}

/// Lets the desktop show wherever the page paints nothing. The compositor
/// draws and blurs what is behind, so the app never sees it, and the
/// compositor's own settings decide where and how strongly. The window
/// asks for nothing: see `BLUR` for why.
pub fn see_through(window: &gtk::ApplicationWindow, view: &WebView) {
    let style = gtk::CssProvider::new();
    style.load_from_string("window.see-through, .sidebar-terminal { background: none; }");
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(window),
        &style,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    window.add_css_class("see-through");
    view.set_background_color(&gtk::gdk::RGBA::new(0.0, 0.0, 0.0, 0.0));
}

/// Makes a window float over the desktop at a fixed size, in the middle of
/// the screen, with the keyboard to itself while it shows. One that
/// `hangs` is at the top of the screen instead, over the middle of the bar.
pub fn panel(window: &gtk::ApplicationWindow, (width, height): (i32, i32), hangs: bool) {
    window.add_css_class("panel");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-panel"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::Exclusive);
    window.set_default_size(width, height);
    if hangs {
        window.set_anchor(Edge::Top, true);
        // It starts at the very top, in the room the bar keeps for itself,
        // so what it draws can come out of the bar.
        window.set_exclusive_zone(-1);
    }
}

/// Puts a panel under everything, where it lies with nothing to see while
/// it is closed, or back over everything.
pub fn lie(window: &gtk::ApplicationWindow, under: bool) {
    window.set_layer(match under {
        true => Layer::Background,
        false => Layer::Overlay,
    });
}

/// Gives a panel the keyboard wherever the pointer goes, or takes it back.
pub fn keyboard(window: &gtk::ApplicationWindow, on: bool) {
    window.set_keyboard_mode(match on {
        true => KeyboardMode::Exclusive,
        false => KeyboardMode::None,
    });
}

/// The room a popup's window keeps around its card for the shadow: above,
/// at each side and below. Above is the gap under the bar and no more. The
/// page leaves the same room around the card it draws.
pub const SHADE: (i32, i32, i32) = (8, 54, 76);

/// How near a card may come to the edges of the screen.
const EDGE: i32 = 12;

/// How large text is set, 1 being usual. A page is drawn that much larger,
/// so a card and the room around it are given that much more.
fn text() -> f64 {
    let dots = gtk::Settings::default().map_or(0, |settings| settings.gtk_xft_dpi());
    match dots > 0 {
        true => (f64::from(dots) / (96.0 * 1024.0)).clamp(0.5, 3.0),
        false => 1.0,
    }
}

/// A popup's window, under the bar. It is as large as its card may ever
/// be and keeps that size while it shows. The page draws the card in it,
/// as large as what the card holds, under the point `at` pixels from the
/// left of the screen. So a card grows and shrinks as its page is drawn,
/// with no window to resize on the way. The window has the keyboard until
/// the person turns to something else.
pub struct Hung {
    window: gtk::ApplicationWindow,
    view: WebView,
    /// The widest and the tallest the card may be, at the usual size of text.
    most: (i32, i32),
    /// How much of the top of the screen the bar has.
    bar: i32,
    at: Cell<i32>,
    watched: RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>,
}

impl Hung {
    pub fn new(
        window: &gtk::ApplicationWindow,
        view: &WebView,
        most: (i32, i32),
        bar: i32,
        at: i32,
    ) -> Rc<Self> {
        // A window kept ready is one already, lying under everything.
        if !window.is_layer_window() {
            ahead(window);
        }
        window.set_layer(Layer::Overlay);
        // The keyboard is the popup's while it shows, wherever the pointer goes.
        window.set_keyboard_mode(KeyboardMode::Exclusive);
        let hung = Rc::new(Self {
            window: window.clone(),
            view: view.clone(),
            most,
            bar,
            at: Cell::new(at),
            watched: RefCell::default(),
        });
        hung.place();
        // A screen set to a larger scale has less room, and text set larger
        // needs more. Either way the window is laid out again.
        let again = || {
            let hung = Rc::downgrade(&hung);
            move || {
                if let Some(hung) = hung.upgrade() {
                    hung.place();
                }
            }
        };
        let mut watched = Vec::new();
        if let Some(screen) = screen() {
            let again = again();
            let heard = screen.connect_geometry_notify(move |_| again());
            watched.push((screen.upcast(), heard));
        }
        if let Some(settings) = gtk::Settings::default() {
            let again = again();
            let heard = settings.connect_gtk_xft_dpi_notify(move |_| again());
            watched.push((settings.upcast(), heard));
        }
        hung.watched.replace(watched);
        hung
    }

    /// Covers the desktop under the bar with a window that shows nothing, for
    /// as long as a popup is open over it. A press anywhere on it is the
    /// person turning away from the popup. The pointer can rest anywhere
    /// meanwhile without the keyboard following it to a tile.
    pub fn catcher(
        &self,
        application: &gtk::Application,
        pressed: impl Fn() + 'static,
    ) -> gtk::ApplicationWindow {
        // GTK hands the compositor nothing for a window with nothing to draw,
        // and a window the compositor never got is not there to be pressed. So
        // this one draws a black too faint to see.
        cover(
            application,
            "catcher",
            "rgb(0 0 0 / 0.01)",
            "clbr-catch",
            self.bar,
            pressed,
        )
    }

    /// Gives the popup the keyboard wherever the pointer goes, or takes it back.
    pub fn keyboard(&self, on: bool) {
        self.window.set_keyboard_mode(match on {
            true => KeyboardMode::Exclusive,
            false => KeyboardMode::None,
        });
    }

    /// Puts the window over everything, or back under everything, where a
    /// closed popup lies with nothing to see, as it did before it was asked for.
    pub fn over(&self, on: bool) {
        self.window.set_layer(match on {
            true => Layer::Overlay,
            false => Layer::Background,
        });
    }

    /// Hangs the card under another point, for an item that has moved.
    pub fn under(&self, at: i32) {
        self.at.set(at);
        self.place();
    }

    /// Lays the window out again, and tells the page where in it the item is.
    fn place(&self) {
        let screen = screen().map(|screen| screen.geometry());
        let screen = screen.map(|screen| (screen.width(), screen.height()));
        let room = room(self.most, text(), self.bar, screen, self.at.get());
        self.window.set_margin(Edge::Left, room.left);
        self.window.set_default_size(room.width, room.height);
        let across = room.across;
        let Some(content) = self.view.user_content_manager() else {
            return;
        };
        // The page's own look can say otherwise. It then misplaces its own card.
        content.remove_all_style_sheets();
        content.add_style_sheet(&UserStyleSheet::new(
            &format!(":root {{ --under: {:.3}vw; }}", across * 100.0),
            UserContentInjectedFrames::TopFrame,
            UserStyleLevel::User,
            &[],
            &[],
        ));
        // The card may have moved without changing size, which the page
        // would not report by itself.
        let moved = "dispatchEvent(new Event('resize'))";
        self.view
            .evaluate_javascript(moved, None, None, gio::Cancellable::NONE, |_| {});
    }
}

/// Where a popup's window goes and how large it is.
#[derive(Debug, PartialEq)]
struct Room {
    /// How far the window is from the left of the screen.
    left: i32,
    width: i32,
    height: i32,
    /// How far across the window the item is, as a share of its width.
    across: f64,
}

/// The window for a card that may grow to `most` at the usual size of
/// text: as large as the largest card the screen has room for under a bar
/// this tall, with the room for the shadow around it, and placed so that a
/// card of any width up to that can hang under the point `at` and stay on
/// the screen.
fn room(most: (i32, i32), text: f64, bar: i32, screen: Option<(i32, i32)>, at: i32) -> Room {
    let grown = |side: i32| (f64::from(side) * text).round() as i32;
    let (top, side, bottom) = (grown(SHADE.0), grown(SHADE.1), grown(SHADE.2));
    let (mut width, mut height) = (grown(most.0), grown(most.1));
    let mut furthest = i32::MAX;
    if let Some((across, down)) = screen {
        width = width.min(across - 2 * EDGE).max(1);
        height = height.min(down - bar - top - EDGE).max(1);
        furthest = across - width - EDGE;
    }
    let left = (at - width / 2).min(furthest).max(EDGE) - side;
    let width = width + 2 * side;
    Room {
        left,
        width,
        height: height + top + bottom,
        across: f64::from(at - left) / f64::from(width),
    }
}

impl Drop for Hung {
    fn drop(&mut self) {
        for (from, heard) in self.watched.take() {
            from.disconnect(heard);
        }
    }
}

/// Returns what to call with where the page drew its card, as shares of
/// the window: from the left, from the top, across and down. A press lands
/// on the popup only there. Anywhere else in its window it lands on what is
/// underneath, as it does on the shadow.
pub fn reach(window: &gtk::ApplicationWindow) -> impl Fn([f64; 4]) + 'static {
    let card = Rc::new(Cell::new(None::<[f64; 4]>));
    let apply = {
        let card = card.clone();
        move |window: &gtk::ApplicationWindow| {
            let (Some([left, top, across, down]), Some(surface)) = (card.get(), window.surface())
            else {
                return;
            };
            let (width, height) = (f64::from(surface.width()), f64::from(surface.height()));
            let card = gtk::cairo::RectangleInt::new(
                (left * width).floor() as i32,
                (top * height).floor() as i32,
                (across * width).ceil() as i32,
                (down * height).ceil() as i32,
            );
            surface.set_input_region(Some(&gtk::cairo::Region::create_rectangle(&card)));
        }
    };
    // The shares hold at any size of the window, and the pixels do not.
    let follow = {
        let apply = apply.clone();
        move |window: &gtk::ApplicationWindow| {
            apply(window);
            let Some(surface) = window.surface() else {
                return;
            };
            for side in ["width", "height"] {
                let (apply, window) = (apply.clone(), window.downgrade());
                surface.connect_notify_local(Some(side), move |_, _| {
                    if let Some(window) = window.upgrade() {
                        apply(&window);
                    }
                });
            }
        }
    };
    follow(window);
    window.connect_realize(follow);
    let window = window.downgrade();
    move |shares| {
        let whole = shares.iter().all(|share| (0.0..=1.0).contains(share));
        card.set(whole.then_some(shares));
        if let Some(window) = window.upgrade() {
            apply(&window);
        }
    }
}

/// Makes a window a popup nobody has asked for yet: under everything, with
/// nothing in it to see. Shown like this, its page is drawn and ready, and
/// becoming a popup is a move, not a start.
pub fn ahead(window: &gtk::ApplicationWindow) {
    window.add_css_class("panel");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-panel"));
    window.set_layer(Layer::Background);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_anchor(Edge::Top, true);
    // The gap under the bar is the top of the room kept for the shadow.
    window.set_margin(Edge::Top, 8 - SHADE.0);
    window.set_anchor(Edge::Left, true);
    let (width, height) = crate::access::POPUP;
    window.set_default_size(width + 2 * SHADE.1, height + SHADE.0 + SHADE.2);
}

/// The screen windows open on.
fn screen() -> Option<gtk::gdk::Monitor> {
    let monitor = gtk::gdk::Display::default()?.monitors().item(0)?;
    monitor.downcast().ok()
}

/// A window that dims the whole screen for as long as a panel hangs under
/// the bar, the bar too: it comes over the bar each time. A press anywhere
/// on it is the person turning away from the panel. The desktop draws this
/// itself, since a page as large as the screen draws half as often as a
/// small one. It is made once and kept: see `dim`.
pub fn dimmer(
    application: &gtk::Application,
    pressed: impl Fn() + 'static,
) -> gtk::ApplicationWindow {
    let window = cover(
        application,
        "dimmer",
        "rgb(0 0 0 / 0.01)",
        "clbr-dim",
        0,
        pressed,
    );
    let style = gtk::CssProvider::new();
    style.load_from_string(&format!(
        "window.dimmer {{ {DIMS}; }} window.dimmer.on {{ background: {DIM}; }}"
    ));
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(&window),
        &style,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    window
}

/// Dims the desktop, or stops. The window is not shown and hidden for
/// that: it comes over the tiles and goes dark, or clears. Once it is
/// clear, `rest` puts it away.
pub fn dim(window: &gtk::ApplicationWindow, on: bool) {
    if on {
        window.set_layer(Layer::Top);
        window.add_css_class("on");
    } else {
        window.remove_css_class("on");
    }
}

/// Puts the window that dims under everything, where it lies with nothing
/// to see and nothing to press.
pub fn rest(window: &gtk::ApplicationWindow) {
    window.set_layer(Layer::Background);
}

/// Listen for presses across the screen, including the drawer. The popup
/// leaves the bar clickable while the dimmer covers it too.
fn cover(
    application: &gtk::Application,
    class: &str,
    colour: &str,
    namespace: &str,
    top: i32,
    pressed: impl Fn() + 'static,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .build();
    let style = gtk::CssProvider::new();
    style.load_from_string(&format!("window.{class} {{ background: {colour}; }}"));
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(&window),
        &style,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    window.add_css_class(class);
    window.init_layer_shell();
    window.set_namespace(Some(namespace));
    // Over the tiles and under what it is for, whichever of the two shows first.
    window.set_layer(Layer::Top);
    window.set_keyboard_mode(KeyboardMode::None);
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.set_exclusive_zone(-1);
    window.set_margin(Edge::Top, top);
    let press = gtk::GestureClick::new();
    press.set_button(0);
    press.connect_pressed(move |_, _, _, _| pressed());
    window.add_controller(press);
    window
}

/// Makes a window a strip along the top of the screen. Tiles keep clear of
/// it, and it never takes the keyboard.
pub fn bar(window: &gtk::ApplicationWindow, height: i32) {
    window.add_css_class("panel");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-bar"));
    window.set_layer(Layer::Top);
    window.set_keyboard_mode(KeyboardMode::None);
    for edge in [Edge::Top, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    // The compositor sets the width. A page has no width of its own to offer.
    window.set_default_size(1, height);
    window.set_size_request(-1, height);
    window.auto_exclusive_zone_enable();
}

/// Reserve space below the bar across workspaces. Use the bar's layer
/// so Hyprland lays out the existing bar first and its buttons stay put.
/// The compositor moves this window and the tiles on the same curve.
pub fn drawer(window: &gtk::ApplicationWindow) {
    window.add_css_class("panel");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-drawer"));
    window.set_layer(Layer::Top);
    // Focus follows interaction with a tab. Opening it leaves the tile's keyboard alone.
    window.set_keyboard_mode(KeyboardMode::OnDemand);
    for edge in [Edge::Top, Edge::Bottom, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.auto_exclusive_zone_enable();
}

/// A layer cannot use a tiled window's resize request. Keep the grab in
/// the host, over the page's left padding, and let the layer's exclusive
/// zone follow the actual width. No page gets a way to move other tiles.
/// `grip` is told when a drag of the edge starts to resize the sidebar,
/// and when the edge is let go.
pub fn drawer_content(
    window: &gtk::ApplicationWindow,
    view: &WebView,
    slot: Option<&gtk::Box>,
    grip: Option<Rc<dyn Fn(bool)>>,
) {
    let Some(monitor) = screen() else {
        window.set_child(Some(view));
        return;
    };
    window.set_monitor(Some(&monitor));
    let layers = gtk::Overlay::new();
    layers.set_child(Some(view));
    if let Some(slot) = slot {
        layers.add_overlay(slot);
        layers.set_clip_overlay(slot, true);
    }
    let edge = gtk::Box::new(gtk::Orientation::Vertical, 0);
    edge.set_halign(gtk::Align::Start);
    edge.set_width_request(9);
    edge.set_cursor_from_name(Some("ew-resize"));
    layers.add_overlay(&edge);
    window.set_child(Some(&layers));

    let file = crate::place::choice("drawer-width");
    let saved = file.as_deref().and_then(saved_width);
    let choice = Rc::new(Cell::new(saved));
    let fit = {
        let choice = choice.clone();
        let weak = window.downgrade();
        move |monitor: &gtk::gdk::Monitor| {
            if let Some(window) = weak.upgrade() {
                window.set_default_size(drawer_width(monitor.geometry().width(), choice.get()), 1);
            }
        }
    };
    fit(&monitor);
    let handler = Cell::new(Some(monitor.connect_geometry_notify(fit)));
    let drag = gtk::GestureDrag::new();
    let click = gtk::GestureClick::new();
    // Hyprland animates the layer. Its local coordinates move during
    // the drag, so adding GTK offsets to the new width causes feedback.
    // Measure from the fixed right edge and keep the original grab inset.
    let moved = Rc::new(Cell::new(false));
    let resize = {
        let (weak, monitor, choice) = (window.downgrade(), monitor.clone(), choice.clone());
        move |drag: &gtk::GestureDrag| {
            let Some(window) = weak.upgrade() else { return };
            let Some((inset, _)) = drag.start_point() else {
                return;
            };
            let Some(x) = crate::hyprland::drawer_drag() else {
                return;
            };
            let area = monitor.geometry();
            let width = dragged_width(area.x(), area.width(), x, inset);
            choice.set(Some(width));
            window.set_default_size(width, 1);
        }
    };
    drag.connect_drag_update({
        let (moved, resize, grip) = (moved.clone(), resize.clone(), grip.clone());
        move |drag, dx, _| {
            // A click can include a motion event with no horizontal travel.
            if !moved.get() && dx.abs() < 2.0 {
                return;
            }
            if !moved.replace(true)
                && let Some(grip) = &grip
            {
                grip(true);
            }
            resize(drag);
        }
    });
    // Keep disk writes out of the motion path. Double-click restores
    // the automatic fifth, including after a later display change.
    click.connect_released({
        let (weak, monitor, choice, file) = (
            window.downgrade(),
            monitor.clone(),
            choice.clone(),
            file.clone(),
        );
        move |_, presses, _, _| {
            if presses == 2
                && let Some(window) = weak.upgrade()
            {
                choice.set(None);
                window.set_default_size(drawer_width(monitor.geometry().width(), None), 1);
                save_width(file.as_deref(), None);
            }
        }
    });
    drag.connect_cancel({
        let (moved, grip) = (moved.clone(), grip.clone());
        move |_, _| {
            if moved.replace(false)
                && let Some(grip) = &grip
            {
                grip(false);
            }
        }
    });
    drag.connect_drag_end(move |drag, _, _| {
        if moved.replace(false) {
            resize(drag);
            save_width(file.as_deref(), choice.get());
            if let Some(grip) = &grip {
                grip(false);
            }
        }
    });
    edge.add_controller(click.clone());
    edge.add_controller(drag.clone());
    drag.group_with(&click);
    window.connect_destroy(move |_| {
        if let Some(handler) = handler.take() {
            monitor.disconnect(handler);
        }
    });
}

fn drawer_width(screen: i32, choice: Option<i32>) -> i32 {
    let usual = ((screen + 2) / 5).max(1);
    choice
        .unwrap_or(usual)
        .clamp(usual.min(200), (screen / 2).max(1))
}

fn dragged_width(left: i32, screen: i32, pointer: i32, inset: f64) -> i32 {
    drawer_width(screen, Some(left + screen - pointer + inset.round() as i32))
}

fn save_width(path: Option<&Path>, width: Option<i32>) {
    if let Some(path) = path
        && remember_width(path, width).is_err()
    {
        eprintln!("Could not save the drawer width.");
    }
}

fn saved_width(path: &Path) -> Option<i32> {
    std::fs::read_to_string(path)
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|width| *width > 0)
}

fn remember_width(path: &Path, width: Option<i32>) -> std::io::Result<()> {
    if let Some(width) = width {
        std::fs::create_dir_all(path.parent().ok_or(std::io::ErrorKind::NotFound)?)?;
        glib::file_set_contents(path, format!("{width}\n").as_bytes())
            .map_err(std::io::Error::other)
    } else {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}

/// How dark the screen goes behind a panel that hangs under the bar, and
/// how long that takes. The compositor does not blur it.
const DIM: &str = "rgba(8,6,10,0.8)";
const DIMS: &str = "transition: background 120ms ease-out";

/// The bar's part in the dimming. The window that dims covers the whole
/// screen and the bar with it. The bar's page is told with `data-dimmed`,
/// and takes its mark away: the panel shows a large one in the same place.
/// An app whose panel hangs under the bar asks for this by the action
/// `dim`, with its own name on the bus, and takes it back with no name.
/// Should that app go away without a word, the bar takes it back by itself.
pub fn dims(application: &gtk::Application, page: &WebView) {
    let dim = gio::SimpleAction::new("dim", Some(glib::VariantTy::STRING));
    let watched: Rc<Cell<Option<gio::WatcherId>>> = Rc::default();
    let page = page.downgrade();
    let set = Rc::new(move |on: bool| {
        let Some(page) = page.upgrade() else {
            return;
        };
        let told = match on {
            true => "document.documentElement.dataset.dimmed = ''",
            false => "delete document.documentElement.dataset.dimmed",
        };
        page.evaluate_javascript(told, None, None, gio::Cancellable::NONE, |_| {});
    });
    dim.connect_activate(move |_, asker| {
        let asker = asker.and_then(|asker| asker.str()).unwrap_or_default();
        if let Some(before) = watched.take() {
            gio::bus_unwatch_name(before);
        }
        if !asker.starts_with("dev.colibrium.app.") {
            return set(false);
        }
        set(true);
        let gone = set.clone();
        watched.set(Some(gio::bus_watch_name(
            gio::BusType::Session,
            asker,
            gio::BusNameWatcherFlags::NONE,
            |_, _, _| {},
            move |_, _| gone(false),
        )));
    });
    application.add_action(&dim);
}

/// Tells the bar the screen is dimmed, or is not any more. Nothing waits
/// for the answer, and with no bar running nothing happens.
pub fn dim_bar(application: &gtk::Application, on: bool) {
    let (Some(bus), Some(own)) = (application.dbus_connection(), application.application_id())
    else {
        return;
    };
    let asker = if on { own.as_str() } else { "" };
    let none: std::collections::HashMap<String, glib::Variant> = Default::default();
    let asked = ("dim", vec![asker.to_variant()], none).to_variant();
    bus.call(
        Some("dev.colibrium.app.bar"),
        "/dev/colibrium/app/bar",
        "org.gtk.Actions",
        "Activate",
        Some(&asked),
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        1000,
        gio::Cancellable::NONE,
        |_| {},
    );
}

/// Makes a window a column in the top right corner, under the bar. It starts
/// as a sliver and `fit` gives it the height of what its page holds. It
/// never takes the keyboard.
pub fn corner(window: &gtk::ApplicationWindow, width: i32) {
    window.add_css_class("panel");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-corner"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    for edge in [Edge::Top, Edge::Right] {
        window.set_anchor(edge, true);
        window.set_margin(edge, 12);
    }
    window.set_default_size(width, 1);
}

/// Makes a window a card low in the middle of the screen. Like a corner it
/// starts as a sliver, `fit` gives it the height of what its page holds, and
/// it never takes the keyboard. It never takes the pointer either: a press
/// on it lands on what is underneath.
pub fn sign(window: &gtk::ApplicationWindow, width: i32) {
    window.add_css_class("panel");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-sign"));
    window.set_layer(Layer::Overlay);
    window.set_keyboard_mode(KeyboardMode::None);
    window.set_anchor(Edge::Bottom, true);
    window.set_margin(Edge::Bottom, 96);
    window.set_default_size(width, 1);
    window.connect_realize(|window| {
        if let Some(surface) = window.surface() {
            surface.set_input_region(Some(&gtk::cairo::Region::create()));
        }
    });
}

/// Returns what to call with the height of a corner's page. The window
/// grows at once, and shrinks when the page has been still for a moment, so
/// something leaving can finish its move.
pub fn fit(window: &gtk::ApplicationWindow, width: i32, most: i32) -> impl Fn(i32) + 'static {
    let wanted = Rc::new(Cell::new(1));
    let apply = {
        let (window, wanted) = (window.downgrade(), wanted.clone());
        move || {
            if let Some(window) = window.upgrade() {
                window.set_default_size(width, wanted.get());
            }
        }
    };
    let later = settle(Duration::from_millis(250), apply.clone());
    move |height| {
        let height = height.clamp(1, most);
        match height > wanted.replace(height) {
            true => apply(),
            false => later(),
        }
    }
}

/// A bar is too small to hold what the desktop says to the person, so the
/// card and the notice get a window of their own in the middle of the
/// screen, or under the bar for a notice. It shows only while one of them
/// does, and takes the keyboard only for the card.
pub fn aside(
    application: &gtk::Application,
    card: &gtk::Widget,
    notice: &gtk::Widget,
) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::builder()
        .application(application)
        .decorated(false)
        .build();
    window.add_css_class("aside");
    window.init_layer_shell();
    window.set_namespace(Some("clbr-ask"));
    window.set_layer(Layer::Overlay);
    window.set_margin(Edge::Top, 12);
    let stack = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.append(card);
    stack.append(notice);
    window.set_child(Some(&stack));
    let follow = {
        let (window, card, notice) = (window.clone(), card.clone(), notice.clone());
        move || {
            // Each one's own setting: neither counts as showing while this window is hidden.
            let asking = card.get_visible();
            // A notice must not take the keyboard from the app in use: it
            // sits under the bar and waits for the pointer.
            window.set_keyboard_mode(match asking {
                true => KeyboardMode::Exclusive,
                false => KeyboardMode::None,
            });
            window.set_anchor(Edge::Top, !asking);
            window.set_visible(asking || notice.get_visible());
        }
    };
    follow();
    for part in [card, notice] {
        let follow = follow.clone();
        part.connect_visible_notify(move |_| follow());
    }
    window
}

/// Like `present`, with `above` drawn over the page by the host, the last on
/// top. A panel's page is drawn into the panel's own surface, not handed to
/// the compositor apart from it: the compositor blurs behind a panel only
/// where that surface is painted.
pub fn present_under(
    window: &gtk::ApplicationWindow,
    view: &WebView,
    above: &[&gtk::Widget],
    opaque: bool,
) {
    let layers = gtk::Overlay::new();
    match window.has_css_class("panel") {
        true => layers.set_child(Some(view)),
        false => layers.set_child(Some(&offloaded(view, opaque))),
    }
    for layer in above {
        layers.add_overlay(*layer);
    }
    window.set_child(Some(&layers));
    window.present();
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Option<(i32, i32)> = Some((3840, 2160));

    #[test]
    fn the_drawer_reserves_a_fifth_of_the_logical_width() {
        assert_eq!(drawer_width(2560, None), 512);
        assert_eq!(drawer_width(3840, None), 768);
        assert_eq!(drawer_width(1366, None), 273);
        assert_eq!(drawer_width(1024, None), 205);
    }

    #[test]
    fn dragging_the_left_edge_follows_the_pointer_and_leaves_room_for_tiles() {
        assert_eq!(dragged_width(0, 2560, 1988, 4.0), 576);
        assert_eq!(dragged_width(-2560, 2560, -540, 4.0), 544);
        assert_eq!(dragged_width(0, 2560, 2500, 4.0), 200);
        assert_eq!(dragged_width(0, 2560, 1100, 4.0), 1280);
        assert_eq!(drawer_width(1024, Some(740)), 512);
        assert_eq!(drawer_width(0, Some(740)), 1);
    }

    #[test]
    fn the_drawer_remembers_a_drag_and_can_return_to_automatic_width() {
        let file = std::env::temp_dir().join(format!("clbr-width-{}", std::process::id()));
        remember_width(&file, Some(634)).unwrap();
        assert_eq!(saved_width(&file), Some(634));
        remember_width(&file, None).unwrap();
        assert_eq!(saved_width(&file), None);
        assert!(!file.exists());
    }

    #[test]
    fn a_popup_hangs_under_its_item() {
        let room = room((460, 860), 1.0, 48, SCREEN, 2000);
        assert_eq!((room.left, room.width, room.height), (1716, 568, 944));
        // The item is over the middle of the window, so a card of any width is under it.
        assert_eq!(room.across, 0.5);
    }

    #[test]
    fn a_popup_stays_on_the_screen() {
        let right = room((460, 860), 1.0, 48, SCREEN, 3830);
        // The widest card ends 12 from the edge, and its shadow's room goes past it.
        assert_eq!(right.left + SHADE.1 + 460, 3840 - 12);
        assert!(right.across > 0.5);
        let left = room((460, 860), 1.0, 48, SCREEN, 5);
        assert_eq!(left.left + SHADE.1, 12);
        assert!(left.across < 0.5);
    }

    #[test]
    fn a_popup_is_no_larger_than_the_screen_has_room_for() {
        // A 4K screen at four times the scale.
        let room = room((460, 860), 1.0, 48, Some((960, 540)), 900);
        assert_eq!(room.height - SHADE.0 - SHADE.2, 540 - 48 - 8 - 12);
        assert_eq!(room.width, 568);
        let narrow = super::room((460, 860), 1.0, 48, Some((400, 540)), 200);
        assert_eq!(narrow.width - 2 * SHADE.1, 400 - 24);
    }

    #[test]
    fn larger_text_gets_a_larger_popup() {
        let room = room((460, 860), 1.25, 48, SCREEN, 2000);
        assert_eq!((room.width, room.height), (575 + 2 * 68, 1075 + 10 + 95));
    }

    #[test]
    fn a_popup_without_a_screen_is_still_placed() {
        let room = room((380, 420), 1.0, 0, None, 0);
        assert_eq!((room.left, room.width, room.height), (12 - 54, 488, 504));
    }
}
