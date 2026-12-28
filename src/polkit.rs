//! Asks the person for their password when the system needs one. Anything
//! that goes through polkit, such as `pkexec`, is sent here once the agent
//! has said it answers for this session. The password is checked by
//! polkit's own helper, which tells polkit the result. This process never
//! learns more than whether it was right.
use crate::secret::{Ask, Card};
use gtk::{gio, glib, prelude::*};
use std::{cell::RefCell, collections::HashMap, ffi::CStr, path::Path, process::Command, rc::Rc};

const AUTHORITY: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_CALLS: &str = "org.freedesktop.PolicyKit1.Authority";
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";
const FAILED: &str = "org.freedesktop.PolicyKit1.Error.Failed";

/// Where polkit reaches this agent.
const PATH: &str = "/dev/colibrium/agent";
const AGENT: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const INTERFACE: &str = r#"<node><interface name="org.freedesktop.PolicyKit1.AuthenticationAgent">
  <method name="BeginAuthentication">
    <arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
    <arg type="a{ss}" direction="in"/><arg type="s" direction="in"/><arg type="a(sa{sv})" direction="in"/>
  </method>
  <method name="CancelAuthentication"><arg type="s" direction="in"/></method>
</interface></node>"#;

/// Where polkit's helper listens. It checks a password and tells polkit.
const HELPER: &str = "/run/polkit/agent-helper.socket";

/// What running a program as the administrator is called.
const RUN: &str = "org.freedesktop.policykit.exec";

/// The process the desktop itself has started to run a command as the
/// administrator, by its number, and what the card for it should say. The
/// system tells the agent which process asked, and no process can claim to
/// be another. Any other request gets the system's own words.
pub type Expected = Rc<RefCell<Option<(u32, Ask)>>>;

/// How one try at the password ended.
#[derive(Debug, PartialEq)]
enum Tried {
    Allowed,
    /// With what the system said about it, if anything.
    Wrong(String),
    Cancelled,
    /// The helper could not be reached or said something unknown.
    Broken,
}

/// One line the helper sends.
#[derive(Debug, PartialEq)]
enum Line {
    /// It wants an answer typed, usually the password.
    Wants,
    Says(String),
    Allowed,
    Wrong,
    Unknown,
}

/// Undoes the escaping the helper puts on each line, as far as a line of
/// text needs: a backslash before a letter, a quote or another backslash.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut letters = line.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            out.push(letter);
            continue;
        }
        match letters.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r' | 'b' | 'f' | 'v') | None => {}
            Some(other) => out.push(other),
        }
    }
    out
}

fn read(line: &str) -> Line {
    let after = |start: &str| line.strip_prefix(start).map(str::to_owned);
    if line.starts_with("PAM_PROMPT_ECHO_OFF ") || line.starts_with("PAM_PROMPT_ECHO_ON ") {
        Line::Wants
    } else if let Some(said) = after("PAM_ERROR_MSG ").or_else(|| after("PAM_TEXT_INFO ")) {
        Line::Says(said)
    } else if line.starts_with("SUCCESS") {
        Line::Allowed
    } else if line.starts_with("FAILURE") {
        Line::Wrong
    } else {
        Line::Unknown
    }
}

/// One conversation with the helper, opened only once the person has typed
/// a password. The system counts a conversation that is opened and then
/// dropped as a failed login, and three of those lock the account. So a
/// card that is closed must never have opened one.
async fn attempt(card: &Card, user: &str, cookie: &str, password: String) -> Tried {
    let priority = glib::Priority::DEFAULT;
    let address = gio::UnixSocketAddress::new(Path::new(HELPER));
    let mut typed = Some(password);
    let wipe = |typed: &mut Option<String>| {
        if let Some(password) = typed.take() {
            password.into_bytes().fill(0);
        }
    };
    let Ok(link) = gio::SocketClient::new().connect_future(&address).await else {
        wipe(&mut typed);
        return Tried::Broken;
    };
    let out = link.output_stream();
    let lines = gio::DataInputStream::new(&link.input_stream());
    let opening = format!("{user}\n{cookie}\n").into_bytes();
    if out.write_all_future(opening, priority).await.is_err() {
        wipe(&mut typed);
        return Tried::Broken;
    }
    // What the system says on the way, such as that the account is locked.
    let mut told: Vec<String> = Vec::new();
    loop {
        let Ok(Some(line)) = lines.read_line_utf8_future(priority).await else {
            wipe(&mut typed);
            return Tried::Broken;
        };
        match read(&plain(&line)) {
            Line::Wants => {
                // The first thing wanted is the password already typed.
                // Anything wanted after it is asked for on the card.
                let answer = match typed.take() {
                    Some(password) => Some(password),
                    None => {
                        card.say(&told.join(" "));
                        card.password().await
                    }
                };
                let Some(mut answer) = answer else {
                    return Tried::Cancelled;
                };
                card.busy(true);
                answer.push('\n');
                // What was typed is wiped once it is sent.
                match out.write_all_future(answer.into_bytes(), priority).await {
                    Ok((mut sent, _, _)) => sent.fill(0),
                    Err((mut kept, _)) => {
                        kept.fill(0);
                        return Tried::Broken;
                    }
                }
            }
            Line::Says(said) => told.push(said.trim().to_owned()),
            Line::Allowed => return Tried::Allowed,
            Line::Wrong => {
                wipe(&mut typed);
                told.retain(|said| !said.is_empty());
                return Tried::Wrong(told.join(" "));
            }
            Line::Unknown => {
                wipe(&mut typed);
                return Tried::Broken;
            }
        }
    }
}

/// Asks until the password is right or the person gives up. Nothing is
/// opened with the system until a password is typed, so giving up costs nothing.
async fn converse(card: &Card, user: &str, cookie: &str) -> bool {
    loop {
        let Some(password) = card.password().await else {
            return false;
        };
        card.busy(true);
        match attempt(card, user, cookie, password).await {
            Tried::Allowed => return true,
            Tried::Cancelled => return false,
            // The system's own words come first, as when the account is locked.
            Tried::Wrong(said) if !said.is_empty() => card.say(&said),
            Tried::Wrong(_) => card.say("That password was not right. Try again."),
            Tried::Broken => card.say("The desktop could not check the password. Try again."),
        }
    }
}

fn name_of(uid: u32) -> Option<String> {
    // SAFETY: getpwuid returns null or a record that stays valid until the
    // next call, and this thread makes no other before copying the name.
    let record = unsafe { libc::getpwuid(uid) };
    if record.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr((*record).pw_name) };
    name.to_str().ok().map(str::to_owned)
}

/// Whose password to ask for: the person's own if they may answer, or the
/// first administrator polkit names.
fn identity(identities: &glib::Variant) -> Option<String> {
    let mine = unsafe { libc::getuid() };
    let users = identities.iter().filter_map(|identity| {
        let user = identity.child_value(0).str() == Some("unix-user");
        let facts = glib::VariantDict::new(Some(&identity.child_value(1)));
        facts.lookup::<u32>("uid").ok().flatten().filter(|_| user)
    });
    let users: Vec<u32> = users.collect();
    let chosen = users.iter().find(|uid| **uid == mine).or(users.first())?;
    name_of(*chosen)
}

/// What the card says. A command the desktop expected gets the desktop's
/// words. Anything else gets the system's, with the command when there is one.
fn describe(
    expected: &Expected,
    action: &str,
    message: &str,
    details: &HashMap<String, String>,
    user: &str,
) -> Ask {
    // The system fills these in itself: who asked it, and for whom.
    let number = |name: &str| details.get(name).and_then(|pid| pid.parse::<u32>().ok());
    let (caller, subject) = (number("polkit.caller-pid"), number("polkit.subject-pid"));
    let ours = expected.borrow().as_ref().is_some_and(|(started, _)| {
        action == RUN && caller == Some(*started) && subject == Some(std::process::id())
    });
    let known = if ours { expected.take() } else { None };
    let mut ask = match known {
        Some((_, ask)) => ask,
        None => {
            let title = match message.trim() {
                "" => "Something on this computer needs your password".to_owned(),
                message => message.to_owned(),
            };
            Ask {
                title,
                lines: vec![format!("The system calls this {action}.")],
                note: String::new(),
                act: "Allow".to_owned(),
            }
        }
    };
    let asked = Some(ask.note).filter(|note| !note.is_empty());
    let asked = asked.map(|note| format!("{note} ")).unwrap_or_default();
    ask.note = format!("{asked}Type the password for {user} to allow it.");
    ask
}

/// The login session this desktop runs in, which polkit sends requests for.
fn session() -> Option<String> {
    let known = std::env::var("XDG_SESSION_ID")
        .ok()
        .filter(|id| !id.is_empty());
    known.or_else(|| {
        let uid = unsafe { libc::getuid() }.to_string();
        let shown = Command::new("loginctl")
            .args(["show-user", &uid, "-p", "Display", "--value"])
            .output()
            .ok()?;
        let id = String::from_utf8(shown.stdout).ok()?.trim().to_owned();
        Some(id).filter(|id| !id.is_empty())
    })
}

/// Tells polkit that this process asks for passwords in this session, and
/// answers for as long as the returned connection is kept. `card` is shown
/// for each request, one at a time.
pub fn listen(card: &Card, expected: &Expected) -> Result<gio::DBusConnection, String> {
    let bus = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE)
        .map_err(|error| format!("no system bus: {error}"))?;
    let node = gio::DBusNodeInfo::for_xml(INTERFACE).expect("expected a valid interface");
    let interface = node
        .lookup_interface(AGENT)
        .expect("expected the interface just described");
    // The request being answered, by the name polkit gave it.
    let answering: Rc<RefCell<Option<String>>> = Rc::default();
    let (card, expected) = (card.clone(), expected.clone());
    bus.register_object(PATH, &interface)
        .method_call(move |_, _, _, _, method, input, reply| {
            let text = |at: usize| input.child_value(at).str().unwrap_or("").to_owned();
            match method {
                "BeginAuthentication" => {
                    let (action, message, cookie) = (text(0), text(1), text(4));
                    let details: HashMap<String, String> =
                        input.child_value(3).get().unwrap_or_default();
                    if answering.borrow().is_some() {
                        let busy = "The desktop is already asking for a password.";
                        return reply.return_dbus_error(FAILED, busy);
                    }
                    let Some(user) = identity(&input.child_value(5)) else {
                        let nobody = "Nobody who may allow this has a password to ask for.";
                        return reply.return_dbus_error(FAILED, nobody);
                    };
                    let ask = describe(&expected, &action, &message, &details, &user);
                    answering.replace(Some(cookie.clone()));
                    let (card, answering) = (card.clone(), answering.clone());
                    glib::spawn_future_local(async move {
                        card.show(&ask);
                        let allowed = converse(&card, &user, &cookie).await;
                        card.hide();
                        answering.take();
                        match allowed {
                            true => reply.return_value(None),
                            false => {
                                reply.return_dbus_error(CANCELLED, "The person did not allow it.")
                            }
                        }
                    });
                }
                "CancelAuthentication" => {
                    // Whoever asked has gone, so the card goes too.
                    if answering.borrow().as_deref() == Some(text(0).as_str()) {
                        card.dismiss();
                    }
                    reply.return_value(None);
                }
                _ => reply.return_error(gio::IOErrorEnum::NotSupported, "No such method."),
            }
        })
        .build()
        .map_err(|error| format!("could not answer polkit: {error}"))?;
    let session = session().ok_or("no login session to answer for")?;
    let subject = (
        "unix-session",
        HashMap::from([("session-id", session.to_variant())]),
    );
    bus.call_sync(
        Some(AUTHORITY),
        AUTHORITY_PATH,
        AUTHORITY_CALLS,
        "RegisterAuthenticationAgent",
        Some(&(subject, "en_US.UTF-8", PATH).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    )
    .map_err(|error| format!("polkit did not take this agent: {error}"))?;
    Ok(bus)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request as the system passes it on: who asked it, and for whom.
    fn asked(expected: &Expected, action: &str, caller: u32, subject: u32) -> Ask {
        let details = HashMap::from([
            ("polkit.caller-pid".to_owned(), caller.to_string()),
            ("polkit.subject-pid".to_owned(), subject.to_string()),
        ]);
        let message = "Authentication is needed";
        describe(expected, action, message, &details, "ada")
    }

    fn ours() -> Ask {
        Ask {
            title: "Install galculator?".to_owned(),
            lines: vec!["A calculator".to_owned()],
            note: "Software asked for this.".to_owned(),
            act: "Install".to_owned(),
        }
    }

    #[test]
    fn reads_what_the_helper_sends() {
        assert_eq!(read("PAM_PROMPT_ECHO_OFF Password: "), Line::Wants);
        let locked = Line::Says("Account locked".to_owned());
        assert_eq!(read("PAM_ERROR_MSG Account locked"), locked);
        assert_eq!(read("PAM_TEXT_INFO Wait"), Line::Says("Wait".to_owned()));
        assert_eq!(read("SUCCESS"), Line::Allowed);
        assert_eq!(read("FAILURE"), Line::Wrong);
        assert_eq!(read("anything else"), Line::Unknown);
        let escaped = r#"PAM_TEXT_INFO a\tb \"c\" d\\e"#;
        assert_eq!(plain(escaped), "PAM_TEXT_INFO a\tb \"c\" d\\e");
    }

    #[test]
    fn the_process_the_desktop_started_gets_its_own_words_once() {
        let (expected, me) = (Expected::default(), std::process::id());
        expected.replace(Some((4242, ours())));
        let shown = asked(&expected, RUN, 4242, me);
        assert_eq!(shown.title, "Install galculator?");
        assert_eq!(shown.act, "Install");
        let note = "Software asked for this. Type the password for ada to allow it.";
        assert_eq!(shown.note, note);
        // It was used up, so the same process asking again is a stranger.
        assert_eq!(
            asked(&expected, RUN, 4242, me).title,
            "Authentication is needed"
        );
    }

    #[test]
    fn another_process_never_gets_the_desktops_words() {
        let (expected, me) = (Expected::default(), std::process::id());
        expected.replace(Some((4242, ours())));
        let other = asked(&expected, RUN, 4243, me);
        assert_eq!(other.title, "Authentication is needed");
        assert_eq!(
            other.lines,
            ["The system calls this org.freedesktop.policykit.exec."]
        );
        assert_eq!(other.act, "Allow");
        assert_eq!(other.note, "Type the password for ada to allow it.");
        // The desktop's own is still waiting for its process.
        assert!(expected.borrow().is_some());
        // The same process under another action, or acting for someone else, is not it either.
        assert_eq!(asked(&expected, "org.example.other", 4242, me).act, "Allow");
        assert_eq!(asked(&expected, RUN, 4242, me + 1).act, "Allow");
        let none = HashMap::new();
        assert_eq!(describe(&expected, RUN, "", &none, "ada").act, "Allow");
    }
}
