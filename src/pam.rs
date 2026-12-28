//! Asks the system whether a password is the person's. The system's own
//! checker decides, by its own rules, and counts the wrong ones. This
//! process learns only whether it was right, and what the system said.
use std::{
    ffi::{CStr, CString, c_char, c_int, c_void},
    ptr,
};

/// Whose rules the password is checked by: the ones for a login at the
/// computer itself. They come with the system, so nothing is installed.
pub const SERVICE: &str = "system-local-login";

const SUCCESS: c_int = 0;
const BUFFER: c_int = 5;
const TALK: c_int = 19;
const HIDDEN: c_int = 1;
const SHOWN: c_int = 2;
const ERROR: c_int = 3;
const INFO: c_int = 4;

#[repr(C)]
struct Message {
    style: c_int,
    text: *const c_char,
}

#[repr(C)]
struct Response {
    text: *mut c_char,
    code: c_int,
}

type Talk = extern "C" fn(c_int, *mut *const Message, *mut *mut Response, *mut c_void) -> c_int;

#[repr(C)]
struct Conversation {
    talk: Talk,
    data: *mut c_void,
}

#[link(name = "pam")]
unsafe extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conversation: *const Conversation,
        handle: *mut *mut c_void,
    ) -> c_int;
    fn pam_authenticate(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut c_void, flags: c_int) -> c_int;
    fn pam_end(handle: *mut c_void, status: c_int) -> c_int;
}

/// How a check ended.
#[derive(Debug, PartialEq)]
pub enum Checked {
    Right,
    /// With what the system said about it, if anything: that the account
    /// is locked, and for how long.
    Wrong(String),
}

/// What the checker is given and what it says back.
struct Said {
    password: CString,
    told: Vec<String>,
}

/// Answers the checker: the password for anything it wants typed, and
/// nothing for what it only says, which is kept for the person.
extern "C" fn talk(
    count: c_int,
    messages: *mut *const Message,
    responses: *mut *mut Response,
    data: *mut c_void,
) -> c_int {
    if count <= 0 || messages.is_null() || responses.is_null() || data.is_null() {
        return TALK;
    }
    let count = count as usize;
    // SAFETY: the checker frees the answers with `free`, so they are made
    // with `calloc` and `strdup`. `data` is the `Said` that `check` owns
    // for as long as the checker runs, and `messages` holds `count` entries.
    unsafe {
        let said = &mut *(data as *mut Said);
        let answers = libc::calloc(count, size_of::<Response>()) as *mut Response;
        if answers.is_null() {
            return BUFFER;
        }
        for index in 0..count {
            let message = *messages.add(index);
            if message.is_null() {
                continue;
            }
            match (*message).style {
                HIDDEN | SHOWN => {
                    (*answers.add(index)).text = libc::strdup(said.password.as_ptr());
                }
                ERROR | INFO if !(*message).text.is_null() => {
                    let text = CStr::from_ptr((*message).text).to_string_lossy();
                    said.told.push(text.trim().to_owned());
                }
                _ => {}
            }
        }
        *responses = answers;
    }
    SUCCESS
}

/// Checks `password` for `user`. It can take a few seconds, as the system
/// waits after a wrong one, so it is called away from the main loop. An
/// empty password is never sent: it is not an answer, and a wrong one counts.
pub fn check(user: &str, password: Vec<u8>) -> Checked {
    let wrong = |said: &str| Checked::Wrong(said.to_owned());
    let mut password = password;
    if password.is_empty() {
        return wrong("");
    }
    let (Ok(service), Ok(name)) = (CString::new(SERVICE), CString::new(user)) else {
        password.fill(0);
        return wrong("");
    };
    // A password with an empty byte in it cannot be the person's.
    let Ok(typed) = CString::new(password) else {
        return wrong("");
    };
    let mut said = Said {
        password: typed,
        told: Vec::new(),
    };
    let conversation = Conversation {
        talk,
        data: &mut said as *mut Said as *mut c_void,
    };
    let mut handle = ptr::null_mut();
    // SAFETY: every pointer given outlives the calls, and the handle is
    // ended once, with the result of the last call, as the library asks.
    let result = unsafe {
        let mut result = pam_start(service.as_ptr(), name.as_ptr(), &conversation, &mut handle);
        if result == SUCCESS {
            result = pam_authenticate(handle, 0);
            if result == SUCCESS {
                result = pam_acct_mgmt(handle, 0);
            }
            pam_end(handle, result);
        }
        result
    };
    // The password is wiped where this process kept it.
    let mut typed = said.password.into_bytes();
    typed.fill(0);
    match result {
        SUCCESS => Checked::Right,
        _ => Checked::Wrong(said.told.join(" ")),
    }
}

/// How many wrong passwords in a row the system allows before it locks the
/// account, and for how many seconds. The rule is read from where the
/// system keeps it: on the lines of its checker, or else in its own file,
/// or else the numbers it uses when neither says.
pub fn rule(lines: &str, file: &str) -> (u32, u32) {
    let number = |text: &str, name: &str| {
        text.split_whitespace()
            .filter_map(|word| word.strip_prefix(name)?.strip_prefix('='))
            .find_map(|value| value.parse::<u32>().ok())
    };
    let counted = lines
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#') && line.contains("pam_faillock.so"));
    let counted = counted.collect::<Vec<_>>().join(" ");
    // In the file a line is `name = value`, and one with a # is not read.
    let kept = file
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.replace(' ', ""));
    let kept = kept.collect::<Vec<_>>().join(" ");
    let read = |name: &str, usual: u32| {
        number(&counted, name)
            .or_else(|| number(&kept, name))
            .unwrap_or(usual)
    };
    (read("deny", 3), read("unlock_time", 600))
}

/// The rule on this computer.
pub fn rule_here() -> (u32, u32) {
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    rule(
        &read("/etc/pam.d/system-auth"),
        &read("/etc/security/faillock.conf"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_password_is_never_sent() {
        assert_eq!(check("nobody", Vec::new()), Checked::Wrong(String::new()));
    }

    #[test]
    fn reads_the_rule_from_the_checkers_lines_first() {
        let lines = "auth required pam_faillock.so preauth silent deny=10 unlock_time=120\n\
                     auth required pam_unix.so\n";
        assert_eq!(rule(lines, "deny = 5\n"), (10, 120));
    }

    #[test]
    fn reads_the_rule_from_the_file_when_the_lines_do_not_say() {
        let lines = "auth required pam_faillock.so preauth\n";
        let file = "# deny = 3\ndeny = 5\nunlock_time=900\n";
        assert_eq!(rule(lines, file), (5, 900));
    }

    #[test]
    fn falls_back_to_the_systems_own_numbers() {
        let file = "# deny = 4\n# unlock_time = 60\n";
        assert_eq!(
            rule("auth required pam_faillock.so preauth\n", file),
            (3, 600)
        );
        assert_eq!(rule("", ""), (3, 600));
    }

    #[test]
    fn a_line_that_is_switched_off_is_not_read() {
        let lines = "#auth required pam_faillock.so preauth deny=99\n";
        assert_eq!(rule(lines, ""), (3, 600));
    }
}
