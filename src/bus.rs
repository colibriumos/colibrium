//! Takes notifications from apps outside the desktop, which send them the
//! way Linux apps do: to org.freedesktop.Notifications on the session bus.
//! They are kept with the rest, marked as coming from no app of the desktop.
use crate::notes;
use gtk::{gio, prelude::*};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const INTERFACE: &str = r#"<node><interface name="org.freedesktop.Notifications">
  <method name="GetCapabilities"><arg type="as" direction="out"/></method>
  <method name="Notify">
    <arg type="s" direction="in"/><arg type="u" direction="in"/><arg type="s" direction="in"/>
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="as" direction="in"/>
    <arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
    <arg type="u" direction="out"/>
  </method>
  <method name="CloseNotification"><arg type="u" direction="in"/></method>
  <method name="GetServerInformation">
    <arg type="s" direction="out"/><arg type="s" direction="out"/>
    <arg type="s" direction="out"/><arg type="s" direction="out"/>
  </method>
  <signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
</interface></node>"#;

/// A body may carry the few tags the standard allows. They are dropped, and
/// what they wrapped is kept as plain text.
pub fn unmarked(body: &str) -> String {
    let (mut text, mut tag) = (String::new(), false);
    for c in body.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => tag = false,
            c if !tag => text.push(c),
            _ => {}
        }
    }
    let plain = [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&amp;", "&"),
    ];
    plain
        .iter()
        .fold(text, |text, (coded, plain)| text.replace(coded, plain))
}

/// Answers on the session bus for as long as the returned id is kept, and
/// keeps what arrives in `dir`. Another service that already answers there
/// stays in place.
pub fn listen(dir: PathBuf) -> gio::OwnerId {
    let node = gio::DBusNodeInfo::for_xml(INTERFACE).expect("expected a valid interface");
    let interface = node
        .lookup_interface(NAME)
        .expect("expected the interface just described");
    // The standard names a notification by a number. The desktop's ids are kept beside it.
    let sent: Rc<RefCell<HashMap<u32, String>>> = Rc::default();
    let acquired = move |connection: gio::DBusConnection, _: &str| {
        let (dir, sent) = (dir.clone(), sent.clone());
        let registered = connection
            .register_object(PATH, &interface)
            .method_call(move |_, _, _, _, method, input, reply| match method {
                "GetCapabilities" => reply.return_value(Some(&(vec!["body"],).to_variant())),
                "GetServerInformation" => {
                    let about = ("Colibrium", "Colibrium", env!("CARGO_PKG_VERSION"), "1.2");
                    reply.return_value(Some(&about.to_variant()));
                }
                "Notify" => {
                    let text = |at: usize| input.child_value(at).str().unwrap_or("").to_owned();
                    let replaced = input.child_value(1).get::<u32>().unwrap_or(0);
                    let mut sent = sent.borrow_mut();
                    if let Some(old) = sent.remove(&replaced) {
                        notes::dismiss(&dir, &old);
                    }
                    let name = Some(text(0)).filter(|name| !name.trim().is_empty());
                    let name = name.unwrap_or_else(|| "An app".to_owned());
                    let number = match replaced {
                        0 => (1..=u32::MAX).find(|n| !sent.contains_key(n)).unwrap_or(1),
                        number => number,
                    };
                    if let Ok(id) = notes::post(&dir, None, &name, &text(3), &unmarked(&text(4))) {
                        sent.insert(number, id);
                    }
                    // Numbers for what has since been dismissed are let go.
                    sent.retain(|_, id| dir.join(format!("{id}.json")).exists());
                    reply.return_value(Some(&(number,).to_variant()));
                }
                "CloseNotification" => {
                    let number = input.child_value(0).get::<u32>().unwrap_or(0);
                    if let Some(id) = sent.borrow_mut().remove(&number) {
                        notes::dismiss(&dir, &id);
                    }
                    reply.return_value(None);
                }
                _ => reply.return_error(gio::IOErrorEnum::NotSupported, "No such method."),
            })
            .build();
        if registered.is_err() {
            eprintln!("Could not take notifications from apps outside the desktop.");
        }
    };
    gio::bus_own_name(
        gio::BusType::Session,
        NAME,
        gio::BusNameOwnerFlags::NONE,
        acquired,
        |_, _| {},
        |_, _| eprintln!("Another service already takes notifications from other apps."),
    )
}

#[cfg(test)]
mod tests {
    use super::unmarked;

    #[test]
    fn keeps_the_text_of_a_marked_up_body() {
        assert_eq!(unmarked("<b>Build</b> done"), "Build done");
        assert_eq!(unmarked("1 &lt; 2 &amp;&amp; 3 &gt; 2"), "1 < 2 && 3 > 2");
        assert_eq!(unmarked("a > b"), "a > b");
        assert_eq!(unmarked("<a href=\"x\">link</a>"), "link");
    }
}
