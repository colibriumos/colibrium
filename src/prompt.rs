//! What the desktop itself says to the person over an app: the card that
//! asks about access, and the notice that says what was stopped. An app can
//! imitate how they look, but only these record an answer.
use crate::{
    app::{Card, Remedy},
    look,
};
use gtk::{gdk, glib, prelude::*};
use std::{cell::RefCell, rc::Rc};

const STYLE: &str = r#"
.clbr-scrim { background-color: rgba(0, 0, 0, 0.72); }
/* A panel draws its own rounded shape. This matches --round-panel in the kit. */
.panel .clbr-scrim { border-radius: @panel@px; }
/* Beside a bar, the card and the notice stand alone over the desktop. */
window.aside, .aside .clbr-scrim { background: none; }
.aside .clbr-notice { margin: 0; }
/* A bar's notice never has the keyboard, so it shows no focus ring. */
.aside .clbr-notice button:focus { outline: none; }
/* The cards are drawn by the toolkit, not by a page, so they take the
   kit's shapes and colours by value: small corners, one hairline, light
   type. The type is the system's, as the toolkit cannot use the kit's own. */
.clbr-prompt, .clbr-notice {
    background-color: @card@; border: 1px solid @line@;
    font-family: @text@;
}
.clbr-prompt { border-radius: @panel@px; padding: 26px 28px 24px; }
.clbr-prompt .question { color: @ink@; font-size: 21px; font-weight: 500; }
.clbr-prompt .line { color: @ink@; font-size: 17px; }
.clbr-prompt .lines { margin-top: 16px; }
.clbr-prompt .lines > box { padding: 11px 0; border-top: 1px solid @rule@; }
.clbr-prompt .note { color: @quiet@; font-size: 15px; margin: 10px 0 24px; }
.clbr-prompt button, .clbr-notice button {
    all: unset; padding: 6px 16px; border-radius: @round@px;
    background-color: @fill@; color: @ink@; font-size: 17px; font-weight: 400;
}
.clbr-prompt button.allow, .clbr-notice button.remedy { background-color: @accent@; color: @on@; font-weight: 500; }
.clbr-prompt button:focus, .clbr-notice button:focus, .clbr-prompt switch:focus {
    outline: 2px solid @ink@; outline-offset: 2px;
}
.clbr-prompt button:hover, .clbr-notice button:hover { filter: brightness(1.18); }
.clbr-prompt switch { all: unset; min-width: 39px; min-height: 22px; border-radius: @knob@px; background-color: @track@; }
.clbr-prompt switch:checked { background-color: @accent@; }
.clbr-prompt switch:checked slider { background-color: @on@; }
.clbr-prompt switch slider { all: unset; min-width: 17px; min-height: 17px; margin: 2.5px; border-radius: @knob@px; background-color: @ink@; }
/* The card for a password covers the screen, and dims what is behind it. */
window.secret { background: none; }
.secret .clbr-scrim { background-color: rgba(0, 0, 0, 0.6); }
.secret .lines > label { padding: 11px 0; border-top: 1px solid @rule@; }
.secret .note { margin-bottom: 14px; }
.clbr-prompt entry {
    all: unset; min-height: 26px; padding: 7px 12px; margin-bottom: 12px; border-radius: @round@px;
    background-color: @ground@; border: 1px solid @line@; color: @ink@; caret-color: @ink@; font-size: 17px;
}
.clbr-prompt entry:focus-within { border-color: @accent@; }
.clbr-prompt .said { color: @warn@; font-size: 15px; margin-bottom: 12px; }
.clbr-prompt button:disabled, .clbr-prompt entry:disabled { opacity: 0.55; }
.clbr-notice { border-radius: @large@px; padding: 10px 10px 10px 18px; margin: 28px; }
.clbr-notice label { color: @ink@; font-size: 16px; margin-right: 12px; }
.clbr-notice button { padding: 5px 14px; }
"#;

thread_local! {
    /// The look of the cards, loaded once and read again whenever one shows.
    static LOADED: RefCell<Option<(gtk::CssProvider, String)>> = RefCell::default();
}

/// The look of the cards as the person's theme and accent have it.
fn sheet(drawn: &look::Drawn) -> String {
    let look::Colour(red, green, blue, _) = drawn.ink;
    let ink = |solid: f64| look::Colour(red, green, blue, solid).rgba();
    let text = match drawn.text.is_empty() {
        true => "sans-serif",
        false => drawn.text.as_str(),
    };
    let filled = [
        ("@card@", drawn.ground.with(drawn.ink, 0.05).rgba()),
        ("@ground@", drawn.ground.rgba()),
        ("@ink@", ink(1.0)),
        ("@quiet@", ink(0.56)),
        ("@line@", ink(0.1)),
        ("@rule@", ink(0.08)),
        ("@fill@", ink(0.08)),
        ("@track@", ink(0.16)),
        ("@accent@", drawn.accent.rgba()),
        ("@on@", drawn.on_accent.rgba()),
        ("@warn@", drawn.warn.rgba()),
        ("@text@", text.to_owned()),
        ("@round@", format!("{:.0}", drawn.round)),
        ("@large@", format!("{:.0}", drawn.large)),
        ("@panel@", format!("{:.0}", drawn.panel)),
        ("@knob@", format!("{:.0}", drawn.knob.min(11.0))),
    ];
    let fill = |sheet: String, (mark, value): &(&str, String)| sheet.replace(mark, value);
    filled.iter().fold(STYLE.to_owned(), fill)
}

/// Loads the look of the desktop's own cards and notices, and loads it
/// again when the person's theme or accent has changed since.
pub fn style() {
    let now = sheet(&look::worn());
    LOADED.with_borrow_mut(|loaded| match loaded {
        Some((_, before)) if *before == now => {}
        Some((style, before)) => {
            style.load_from_string(&now);
            *before = now;
        }
        None => {
            let style = gtk::CssProvider::new();
            style.load_from_string(&now);
            gtk::style_context_add_provider_for_display(
                &gdk::Display::default().expect("expected a display"),
                &style,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            *loaded = Some((style, now));
        }
    });
}

fn text(class: &str, width: i32) -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .max_width_chars(width)
        .xalign(0.0)
        .css_classes([class])
        .build()
}

/// The first letter in capitals, for a line that starts with the desktop's words.
fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// Puts the keyboard on the button that allows nothing, and shows that it is there.
fn safe(button: &gtk::Button) {
    button.grab_focus();
    if let Some(window) = button.root().and_downcast::<gtk::Window>() {
        window.set_focus_visible(true);
    }
}

/// One thing asked about, with its switch if the card shows one.
type Asked = (&'static str, Option<gtk::Switch>);

#[derive(Clone)]
pub struct Prompt {
    scrim: gtk::Box,
    question: gtk::Label,
    note: gtk::Label,
    lines: gtk::Box,
    asked: Rc<RefCell<Vec<Asked>>>,
    deny: gtk::Button,
    allow: gtk::Button,
}

impl Prompt {
    /// `answer` hears what the person left switched on, or `None` for
    /// "Don't allow", "Cancel" or Escape.
    pub fn new(answer: impl Fn(Option<Vec<&'static str>>) + 'static) -> Prompt {
        style();
        let (question, note) = (text("question", 38), text("note", 38));
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        lines.add_css_class("lines");
        let asked = Rc::new(RefCell::new(
            Vec::<(&'static str, Option<gtk::Switch>)>::new(),
        ));

        let answer = Rc::new(answer);
        let (deny, allow) = (gtk::Button::new(), gtk::Button::new());
        allow.add_css_class("allow");
        deny.connect_clicked({
            let answer = answer.clone();
            move |_| answer(None)
        });
        allow.connect_clicked({
            let (answer, asked) = (answer.clone(), asked.clone());
            move |_| {
                let on =
                    |switch: &Option<gtk::Switch>| switch.as_ref().is_none_or(|s| s.is_active());
                let asked = asked.borrow();
                let chosen = asked.iter().filter(|(_, switch)| on(switch));
                let chosen = chosen.map(|(kind, _)| *kind).collect();
                drop(asked);
                answer(Some(chosen))
            }
        });
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&deny);
        buttons.append(&allow);

        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("clbr-prompt");
        card.set_halign(gtk::Align::Center);
        card.set_valign(gtk::Align::Center);
        card.set_hexpand(true);
        card.set_vexpand(true);
        for part in [
            question.upcast_ref::<gtk::Widget>(),
            lines.upcast_ref(),
            note.upcast_ref(),
            buttons.upcast_ref(),
        ] {
            card.append(part);
        }

        // The scrim covers the app, so nothing under it can be clicked.
        let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
        scrim.add_css_class("clbr-scrim");
        scrim.append(&card);
        scrim.set_visible(false);
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            answer(None);
            glib::Propagation::Stop
        });
        scrim.add_controller(keys);
        // A card shown before the window is on screen takes the keyboard when it appears.
        scrim.connect_map({
            let deny = deny.clone();
            move |_| safe(&deny)
        });
        Prompt {
            scrim,
            question,
            note,
            lines,
            asked,
            deny,
            allow,
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.scrim
    }

    /// Shows everything the app asks for at once. The button that allows
    /// nothing is focused, so Enter never allows by accident.
    pub fn show(&self, card: &Card) {
        style();
        while let Some(line) = self.lines.first_child() {
            self.lines.remove(&line);
        }
        let mut asked = self.asked.borrow_mut();
        asked.clear();
        match (card.review, card.lines.as_slice()) {
            // One thing is a plain question.
            (false, [only]) => {
                let question = format!("{} wants to {}.", card.app, only.words);
                self.question.set_label(&question);
                asked.push((only.kind, None));
            }
            (review, lines) => {
                let question = match review {
                    true => format!("What {} may do", card.app),
                    false => format!("{} asks to do these things", card.app),
                };
                self.question.set_label(&question);
                for line in lines {
                    let row = gtk::Box::new(gtk::Orientation::Horizontal, 28);
                    let label = text("line", 34);
                    label.set_label(&sentence(&line.words));
                    label.set_hexpand(true);
                    let switch = gtk::Switch::builder()
                        .active(line.on)
                        .valign(gtk::Align::Center)
                        .build();
                    switch.update_property(&[gtk::accessible::Property::Label(&sentence(
                        &line.words,
                    ))]);
                    row.append(&label);
                    row.append(&switch);
                    self.lines.append(&row);
                    asked.push((line.kind, Some(switch)));
                }
            }
        }
        self.note.set_label(&match card.review {
            true => format!("Saving starts {} again with these answers.", card.app),
            false => "You can change this later in System, under Access.".to_owned(),
        });
        let plain = asked.iter().all(|(_, switch)| switch.is_none());
        self.deny
            .set_label(if card.review { "Cancel" } else { "Don't allow" });
        self.allow.set_label(match (card.review, plain) {
            (true, _) => "Save",
            (false, true) => "Allow",
            (false, false) => "Allow selected",
        });
        self.scrim.set_visible(true);
        safe(&self.deny);
    }

    pub fn hide(&self) {
        self.scrim.set_visible(false);
    }
}

/// The most lines a notice shows at once.
const LINES: usize = 4;

/// A line along the bottom of an app saying what the desktop stopped and
/// why. It stays until the person dismisses it, and never takes the keyboard
/// from the app unless asked with F6.
#[derive(Clone)]
pub struct Notice {
    bar: gtk::Box,
    words: gtk::Label,
    action: gtk::Button,
    remedy: Rc<RefCell<Option<Remedy>>>,
    /// The lines showing now.
    said: Rc<RefCell<Vec<String>>>,
}

impl Notice {
    /// `act` hears the remedy the person chose. `done` hears that the notice
    /// has gone, so the app can have the keyboard back.
    pub fn new(act: impl Fn(Remedy) + 'static, done: impl Fn() + 'static) -> Notice {
        style();
        let words = text("words", 70);
        words.set_hexpand(true);
        let (action, dismiss) = (gtk::Button::new(), gtk::Button::with_label("Dismiss"));
        action.add_css_class("remedy");
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        bar.add_css_class("clbr-notice");
        bar.set_halign(gtk::Align::Center);
        bar.set_valign(gtk::Align::End);
        action.set_valign(gtk::Align::Center);
        dismiss.set_valign(gtk::Align::Center);
        bar.append(&words);
        bar.append(&action);
        bar.append(&dismiss);
        bar.set_visible(false);

        let remedy = Rc::new(RefCell::new(None::<Remedy>));
        let done = Rc::new(done);
        let close = {
            let (bar, done) = (bar.clone(), done.clone());
            move || {
                bar.set_visible(false);
                done();
            }
        };
        action.connect_clicked({
            let (remedy, close) = (remedy.clone(), close.clone());
            move |_| {
                let chosen = *remedy.borrow();
                close();
                if let Some(chosen) = chosen {
                    act(chosen);
                }
            }
        });
        dismiss.connect_clicked({
            let close = close.clone();
            move |_| close()
        });
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            close();
            glib::Propagation::Stop
        });
        bar.add_controller(keys);
        Notice {
            bar,
            words,
            action,
            remedy,
            said: Rc::default(),
        }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.bar
    }

    /// Adds a line to the notice. Lines already showing stay, so two things
    /// stopped at once are both said.
    pub fn show(&self, text: &str, remedy: Option<Remedy>) {
        style();
        let mut said = self.said.borrow_mut();
        if !self.bar.is_visible() {
            said.clear();
            self.remedy.take();
        }
        if !said.iter().any(|line| line == text) {
            said.push(text.to_owned());
        }
        // A page cannot bury its own window under lines.
        let mut shown = said.iter().take(LINES).cloned().collect::<Vec<_>>();
        if said.len() > LINES {
            shown.push(format!("And {} more.", said.len() - LINES));
        }
        self.words.set_label(&shown.join("\n"));
        let remedy = remedy.or(*self.remedy.borrow());
        self.remedy.replace(remedy);
        self.action.set_visible(remedy.is_some());
        self.action.set_label(match remedy {
            Some(Remedy::Reload) => "Load again",
            _ => "Review access",
        });
        self.bar.set_visible(true);
    }

    pub fn hide(&self) {
        self.bar.set_visible(false);
    }

    /// Moves the keyboard to the notice, if it is showing.
    pub fn focus(&self) -> bool {
        if !self.bar.is_visible() {
            return false;
        }
        let first = match self.action.is_visible() {
            true => self.action.clone(),
            false => self
                .action
                .next_sibling()
                .and_downcast()
                .expect("a dismiss button"),
        };
        first.grab_focus();
        if let Some(window) = self.bar.root().and_downcast::<gtk::Window>() {
            window.set_focus_visible(true);
        }
        true
    }
}
