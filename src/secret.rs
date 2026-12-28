//! The desktop's card for a password. The agent draws it, outside every
//! app, over the whole screen. What is typed goes to the system's checker
//! and nowhere else.
use crate::prompt;
use futures_channel::oneshot;
use gtk::{gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::{cell::RefCell, future::Future, rc::Rc};

/// What the card says before the person types.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ask {
    pub title: String,
    /// What will happen, one fact to a line.
    pub lines: Vec<String>,
    /// Who asked, and whose password is wanted.
    pub note: String,
    /// The word on the button that goes ahead.
    pub act: String,
}

/// The person's answer: a password, or `None` for Cancel or Escape.
type Waiting = Rc<RefCell<Option<oneshot::Sender<Option<String>>>>>;

#[derive(Clone)]
pub struct Card {
    window: gtk::ApplicationWindow,
    title: gtk::Label,
    lines: gtk::Box,
    note: gtk::Label,
    said: gtk::Label,
    entry: gtk::PasswordEntry,
    allow: gtk::Button,
    act: Rc<RefCell<String>>,
    waiting: Waiting,
}

fn label(class: &str) -> gtk::Label {
    gtk::Label::builder()
        .wrap(true)
        .max_width_chars(44)
        .xalign(0.0)
        .css_classes([class])
        .build()
}

impl Card {
    pub fn new(application: &gtk::Application) -> Card {
        prompt::style();
        let window = gtk::ApplicationWindow::builder()
            .application(application)
            .decorated(false)
            .build();
        window.add_css_class("secret");
        window.init_layer_shell();
        window.set_namespace(Some("clbr-ask"));
        window.set_layer(Layer::Overlay);
        // Over everything, the bar included, so nothing else can be pressed meanwhile.
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            window.set_anchor(edge, true);
        }
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::Exclusive);

        let (title, note, said) = (label("question"), label("note"), label("said"));
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        lines.add_css_class("lines");
        let entry = gtk::PasswordEntry::new();
        let (cancel, allow) = (gtk::Button::with_label("Cancel"), gtk::Button::new());
        allow.add_css_class("allow");
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        buttons.set_halign(gtk::Align::End);
        buttons.append(&cancel);
        buttons.append(&allow);

        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("clbr-prompt");
        card.set_halign(gtk::Align::Center);
        card.set_valign(gtk::Align::Center);
        for part in [
            title.upcast_ref::<gtk::Widget>(),
            lines.upcast_ref(),
            note.upcast_ref(),
            entry.upcast_ref(),
            said.upcast_ref(),
            buttons.upcast_ref(),
        ] {
            card.append(part);
        }
        let scrim = gtk::Box::new(gtk::Orientation::Vertical, 0);
        scrim.add_css_class("clbr-scrim");
        card.set_vexpand(true);
        scrim.append(&card);
        window.set_child(Some(&scrim));

        let waiting = Waiting::default();
        let answer = {
            let (waiting, entry) = (waiting.clone(), entry.clone());
            move |typed: bool| {
                let password = typed.then(|| entry.text().to_string());
                // An empty password is not an answer.
                if password.as_ref().is_some_and(String::is_empty) {
                    return;
                }
                entry.set_text("");
                if let Some(heard) = waiting.borrow_mut().take() {
                    let _ = heard.send(password);
                }
            }
        };
        cancel.connect_clicked({
            let answer = answer.clone();
            move |_| answer(false)
        });
        allow.connect_clicked({
            let answer = answer.clone();
            move |_| answer(true)
        });
        entry.connect_activate({
            let answer = answer.clone();
            move |_| answer(true)
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(move |_, key, _, _| match key {
            gdk::Key::Escape => {
                answer(false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        window.add_controller(keys);

        Card {
            window,
            title,
            lines,
            note,
            said,
            entry,
            allow,
            act: Rc::default(),
            waiting,
        }
    }

    /// Puts the card on the screen with what is asked.
    pub fn show(&self, ask: &Ask) {
        prompt::style();
        self.title.set_text(&ask.title);
        while let Some(line) = self.lines.first_child() {
            self.lines.remove(&line);
        }
        for line in &ask.lines {
            let shown = label("line");
            shown.set_text(line);
            self.lines.append(&shown);
        }
        self.lines.set_visible(!ask.lines.is_empty());
        self.note.set_text(&ask.note);
        self.said.set_visible(false);
        self.act.replace(ask.act.clone());
        self.entry.set_text("");
        self.busy(false);
        self.window.present();
        self.entry.grab_focus();
    }

    /// Waits for the person: their password, or `None` if they will not give it.
    pub fn password(&self) -> impl Future<Output = Option<String>> + use<> {
        let (heard, answer) = oneshot::channel();
        self.waiting.replace(Some(heard));
        self.busy(false);
        self.entry.grab_focus();
        async move { answer.await.ok().flatten() }
    }

    /// Says something under the field, such as that the password was wrong.
    pub fn say(&self, text: &str) {
        self.said.set_text(text);
        self.said.set_visible(true);
    }

    /// While the password is being checked nothing more can be typed.
    pub fn busy(&self, checking: bool) {
        self.entry.set_sensitive(!checking);
        self.allow.set_sensitive(!checking);
        match checking {
            true => self.allow.set_label("Checking…"),
            false => self.allow.set_label(&self.act.borrow()),
        }
    }

    /// Answers for the person that they will not give it, as when whoever asked has gone.
    pub fn dismiss(&self) {
        if let Some(heard) = self.waiting.borrow_mut().take() {
            let _ = heard.send(None);
        }
    }

    pub fn hide(&self) {
        self.entry.set_text("");
        self.window.set_visible(false);
    }
}
