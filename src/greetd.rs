//! Talks to the login service, greetd, for the screen that shows before
//! anyone is logged in. That service checks the password and starts the
//! person's session as them. This process, which runs as a login-screen
//! account with nothing of anyone's, only passes the name and the password
//! along and hears whether they were right.
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
};

/// Where the login service says it listens.
pub const SOCKET: &str = "GREETD_SOCK";

/// The longest answer taken from the login service.
const MOST: usize = 1 << 16;

/// How a login ended.
#[derive(Debug, PartialEq)]
pub enum Login {
    /// The session will start once this process ends.
    Started,
    /// The password was not right, with what the system said about it.
    Wrong(String),
    /// The login service could not be reached, or said something unknown.
    Broken(String),
}

fn send(link: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = message.to_string().into_bytes();
    link.write_all(&(body.len() as u32).to_ne_bytes())?;
    link.write_all(&body)?;
    link.flush()
}

fn hear(link: &mut impl Read) -> io::Result<Value> {
    let mut length = [0; 4];
    link.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length) as usize;
    if length > MOST {
        return Err(io::Error::other("the answer is too long"));
    }
    let mut body = vec![0; length];
    link.read_exact(&mut body)?;
    serde_json::from_slice(&body).map_err(io::Error::other)
}

fn ask(link: &mut (impl Read + Write), message: &Value) -> io::Result<Value> {
    send(link, message)?;
    hear(link)
}

/// Logs `user` in over `link` and asks for `command` as their session.
/// The password answers the first thing the service wants typed. Anything
/// it wants after that cannot be answered here, so the login is given up.
pub fn login(
    link: &mut (impl Read + Write),
    user: &str,
    password: Vec<u8>,
    command: &[&str],
    with: &[&str],
) -> Login {
    let mut password = password;
    let mut typed = String::from_utf8(std::mem::take(&mut password)).ok();
    let wipe = |typed: &mut Option<String>| {
        if let Some(password) = typed.take() {
            password.into_bytes().fill(0);
        }
    };
    let broken = |why: io::Error| Login::Broken(why.to_string());
    // Giving up tells the service, so it keeps nothing half done.
    let give_up = |link: &mut _| {
        let _ = ask(link, &json!({ "type": "cancel_session" }));
    };
    let mut told: Vec<String> = Vec::new();
    let mut answer = match ask(link, &json!({ "type": "create_session", "username": user })) {
        Ok(answer) => answer,
        Err(why) => {
            wipe(&mut typed);
            return broken(why);
        }
    };
    loop {
        match answer["type"].as_str() {
            Some("success") => break,
            Some("error") => {
                wipe(&mut typed);
                give_up(link);
                let said = answer["description"].as_str().unwrap_or_default();
                return match answer["error_type"].as_str() {
                    Some("auth_error") => Login::Wrong(told.join(" ")),
                    _ => Login::Broken(said.to_owned()),
                };
            }
            Some("auth_message") => {
                let kind = answer["auth_message_type"].as_str().unwrap_or_default();
                let reply = match kind {
                    "secret" | "visible" => match typed.take() {
                        Some(password) => {
                            let reply = json!({ "type": "post_auth_message_response", "response": password });
                            password.into_bytes().fill(0);
                            reply
                        }
                        None => {
                            give_up(link);
                            return Login::Wrong(told.join(" "));
                        }
                    },
                    _ => {
                        let said = answer["auth_message"].as_str().unwrap_or_default().trim();
                        if !said.is_empty() {
                            told.push(said.to_owned());
                        }
                        json!({ "type": "post_auth_message_response" })
                    }
                };
                answer = match ask(link, &reply) {
                    Ok(answer) => answer,
                    Err(why) => {
                        wipe(&mut typed);
                        return broken(why);
                    }
                };
            }
            _ => {
                wipe(&mut typed);
                give_up(link);
                return Login::Broken("The login service said something unknown.".to_owned());
            }
        }
    }
    wipe(&mut typed);
    let start = json!({ "type": "start_session", "cmd": command, "env": with });
    match ask(link, &start) {
        Ok(answer) if answer["type"] == "success" => Login::Started,
        Ok(answer) => {
            give_up(link);
            Login::Broken(
                answer["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
            )
        }
        Err(why) => broken(why),
    }
}

/// Logs `user` in with the login service this process was started by.
pub fn login_here(user: &str, password: Vec<u8>, command: &[&str], with: &[&str]) -> Login {
    let mut password = password;
    let link = std::env::var_os(SOCKET).map(UnixStream::connect);
    match link {
        Some(Ok(mut link)) => login(&mut link, user, password, command, with),
        _ => {
            password.fill(0);
            Login::Broken("There is no login service to ask.".to_owned())
        }
    }
}

/// The people who can log in at the screen, by account name: those the
/// system's list gives a home and a shell of their own. `list` is the text
/// of /etc/passwd.
pub fn people(list: &str) -> Vec<String> {
    let person = |line: &str| {
        let fields: Vec<&str> = line.split(':').collect();
        let [name, _, number, _, _, _, shell] = fields.as_slice() else {
            return None;
        };
        let number: u32 = number.parse().ok()?;
        let logs_in = !shell.ends_with("/nologin") && !shell.ends_with("/false");
        ((1000..60000).contains(&number) && logs_in).then(|| (*name).to_owned())
    };
    list.lines().filter_map(person).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    /// Plays the login service on the other end of a link: hears each
    /// message, and answers with the next of `answers`.
    fn service(mut link: UnixStream, answers: Vec<Value>) -> thread::JoinHandle<Vec<Value>> {
        thread::spawn(move || {
            let mut heard = Vec::new();
            for answer in answers {
                let Ok(message) = hear(&mut link) else { break };
                heard.push(message);
                if send(&mut link, &answer).is_err() {
                    break;
                }
            }
            heard
        })
    }

    fn secret() -> Value {
        json!({ "type": "auth_message", "auth_message_type": "secret", "auth_message": "Password: " })
    }

    #[test]
    fn logs_in_and_asks_for_the_session() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let success = json!({ "type": "success" });
        let played = service(theirs, vec![secret(), success.clone(), success]);
        let ended = login(
            &mut ours,
            "ada",
            b"open".to_vec(),
            &["/opt/session"],
            &["A=1"],
        );
        assert_eq!(ended, Login::Started);
        let heard = played.join().unwrap();
        assert_eq!(
            heard[0],
            json!({ "type": "create_session", "username": "ada" })
        );
        assert_eq!(
            heard[1],
            json!({ "type": "post_auth_message_response", "response": "open" })
        );
        assert_eq!(
            heard[2],
            json!({ "type": "start_session", "cmd": ["/opt/session"], "env": ["A=1"] })
        );
    }

    #[test]
    fn a_wrong_password_is_said_with_the_systems_words_and_given_up() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let locked = json!({ "type": "auth_message", "auth_message_type": "error",
            "auth_message": "The account is locked. " });
        let refused = json!({ "type": "error", "error_type": "auth_error", "description": "no" });
        let answers = vec![locked, secret(), refused, json!({ "type": "success" })];
        let played = service(theirs, answers);
        let ended = login(&mut ours, "ada", b"shut".to_vec(), &["x"], &[]);
        assert_eq!(ended, Login::Wrong("The account is locked.".to_owned()));
        let heard = played.join().unwrap();
        assert_eq!(heard[1], json!({ "type": "post_auth_message_response" }));
        assert_eq!(heard[3], json!({ "type": "cancel_session" }));
    }

    #[test]
    fn a_second_thing_to_type_is_not_answered_with_the_password() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let answers = vec![secret(), secret(), json!({ "type": "success" })];
        let played = service(theirs, answers);
        let ended = login(&mut ours, "ada", b"open".to_vec(), &["x"], &[]);
        assert_eq!(ended, Login::Wrong(String::new()));
        assert_eq!(
            played.join().unwrap()[2],
            json!({ "type": "cancel_session" })
        );
    }

    #[test]
    fn a_service_that_went_away_is_said_as_broken() {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        drop(theirs);
        let ended = login(&mut ours, "ada", b"open".to_vec(), &["x"], &[]);
        assert!(matches!(ended, Login::Broken(_)));
    }

    #[test]
    fn an_answer_that_is_too_long_is_not_read() {
        let (mut ours, mut theirs) = UnixStream::pair().unwrap();
        theirs.write_all(&(u32::MAX).to_ne_bytes()).unwrap();
        assert!(hear(&mut ours).is_err());
    }

    #[test]
    fn lists_only_people_who_can_log_in() {
        let list = "root:x:0:0::/root:/usr/bin/bash\n\
                    greeter:x:960:960::/var/lib/greetd:/usr/bin/nologin\n\
                    ada:x:1000:1000:Ada:/home/ada:/usr/bin/bash\n\
                    kept:x:1001:1001::/home/kept:/usr/bin/nologin\n\
                    nobody:x:65534:65534:Nobody:/:/usr/bin/nologin\n";
        assert_eq!(people(list), ["ada"]);
    }
}
