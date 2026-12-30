//! A private channel for the bundled Assistant view. Installed apps do not
//! have a generic command runner or a route into another view's conversation.
//!
//! While a question is being answered, the agent's CLI may also reach the
//! desktop: through `clbr mcp`, a socket made for that one question, and
//! this view's page. The page makes each call as the Assistant app, so the
//! desktop checks it against the app's manifest and the person's answers
//! as it checks any app. Nothing here decides what an agent may do.
use crate::{appdata, mcp, place};
use futures_channel::oneshot;
use gtk::{gio, glib, prelude::*};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    rc::Rc,
    time::{SystemTime, UNIX_EPOCH},
};
use webkit6::{WebView, prelude::*};

pub fn trusted(root: &Path) -> bool {
    place::shared("apps")
        .and_then(|dir| dir.canonicalize().ok())
        .is_some_and(|dir| root == dir.join("assistant"))
}

fn stop(unit: String) {
    gio::spawn_blocking(move || {
        let _ = Command::new("/usr/bin/systemctl")
            .args(["--user", "stop", &unit])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// Said to an agent whose question is over, or whose tab has gone.
const OVER: &str = "The Assistant is no longer listening. Nothing was done.";

/// How large the record of what agents did may grow before the older half is put aside.
const LOG: u64 = 1 << 20;

/// The tool calls the page has yet to answer, by number.
type Calls = Rc<RefCell<HashMap<u64, oneshot::Sender<Value>>>>;

/// The way in for the agent that answers one question. It is there only
/// while that question is being answered.
struct Tools {
    path: PathBuf,
    service: gio::SocketService,
    calls: Calls,
}

impl Tools {
    fn open(view: &WebView, calls: &Calls, next: &Rc<Cell<u64>>, agent: &str) -> Option<Tools> {
        let dir = place::run("assistant")?;
        appdata::private(&dir).ok()?;
        let path = dir.join(format!("{}.sock", glib::uuid_string_random()));
        let service = gio::SocketService::new();
        service
            .add_address(
                &gio::UnixSocketAddress::new(&path),
                gio::SocketType::Stream,
                gio::SocketProtocol::Default,
                None::<&glib::Object>,
            )
            .ok()?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).ok()?;
        let (view, waiting, next) = (view.downgrade(), calls.clone(), next.clone());
        let agent = agent.to_owned();
        service.connect_incoming(move |_, line, _| {
            let (view, waiting, next) = (view.clone(), waiting.clone(), next.clone());
            glib::spawn_future_local(relay(line.clone(), view, waiting, next, agent.clone()));
            true
        });
        Some(Tools {
            path,
            service,
            calls: calls.clone(),
        })
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        self.service.stop();
        self.service.close();
        let _ = fs::remove_file(&self.path);
        // Whoever still waits hears that the question is over.
        self.calls.borrow_mut().clear();
    }
}

/// What the page said to a tool call, as the socket carries it. Anything
/// that is not plainly a result is a refusal.
fn said(reply: &Value) -> Value {
    match (reply.get("ok"), reply["error"].as_str()) {
        (Some(ok), _) => json!({ "ok": ok }),
        (None, Some(why)) => json!({ "error": why.chars().take(600).collect::<String>() }),
        (None, None) => json!({ "error": OVER }),
    }
}

/// One line of the record: which agent asked for which tool, with what,
/// and whether it was done. Asking for the list of tools is not written.
fn entry(time: u64, agent: &str, request: &Value, said: &Value) -> Option<Value> {
    let tool = request["name"].as_str()?;
    let mut line = json!({
        "time": time, "agent": agent, "tool": tool, "input": request["input"],
        "done": said.get("ok").is_some(),
    });
    if let Some(why) = said["error"].as_str() {
        line["why"] = why.into();
    }
    Some(line)
}

/// Writes down what an agent asked the desktop to do. Only the person can
/// read the folder.
fn record(agent: &str, request: &Value, said: &Value) {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    let time = time.map_or(0, |since| since.as_secs());
    let Some(line) = entry(time, agent, request, said) else {
        return;
    };
    let Some(dir) = place::state("assistant") else {
        return;
    };
    let file = dir.join("log.jsonl");
    let written = appdata::private(&dir).and_then(|()| {
        if fs::metadata(&file).is_ok_and(|about| about.len() > LOG) {
            fs::rename(&file, dir.join("log.1.jsonl"))?;
        }
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&file)?;
        writeln!(log, "{line}")
    });
    if let Err(why) = written {
        eprintln!("Could not write down what the agent did: {why}");
    }
}

/// Passes each request on one connection to the page, and its answer back.
async fn relay(
    line: gio::SocketConnection,
    view: glib::WeakRef<WebView>,
    calls: Calls,
    next: Rc<Cell<u64>>,
    agent: String,
) {
    let input = gio::DataInputStream::new(&line.input_stream());
    let output = line.output_stream();
    while let Ok(Some(text)) = input.read_line_utf8_future(glib::Priority::DEFAULT).await {
        let request = serde_json::from_str::<Value>(&text).ok();
        let request = request.filter(|request| text.len() <= mcp::LINE && request.is_object());
        let answer = match (&request, view.upgrade()) {
            (Some(request), Some(view)) => {
                let number = next.get() + 1;
                next.set(number);
                let (tell, heard) = oneshot::channel();
                calls.borrow_mut().insert(number, tell);
                let script = format!("window.assistantTool?.({number}, {request})");
                view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
                heard.await.unwrap_or_else(|_| json!({ "error": OVER }))
            }
            _ => json!({ "error": OVER }),
        };
        if let Some(request) = &request {
            record(&agent, request, &answer);
        }
        let bytes = format!("{answer}\n").into_bytes();
        let sent = output.write_all_future(bytes, glib::Priority::DEFAULT);
        if sent.await.is_err() {
            break;
        }
    }
}

pub fn attach(view: &WebView, busy: Rc<Cell<bool>>) {
    let content = view.user_content_manager().expect("a view has a manager");
    let pending = Rc::new(RefCell::new(None::<String>));
    let loading = Rc::new(Cell::new(false));
    let tools = Rc::new(RefCell::new(None::<Tools>));
    let calls = Calls::default();
    let next = Rc::new(Cell::new(0));
    let weak = view.downgrade();
    content.register_script_message_handler("colibriumAssistant", None);
    content.connect_script_message_received(Some("colibriumAssistant"), move |_, input| {
        let raw = input.to_str();
        if raw.len() > 512 * 1024 {
            return;
        }
        let Ok(mut request) = serde_json::from_str::<Value>(&raw) else {
            return;
        };
        let Some(id) = request["id"].as_u64() else {
            return;
        };
        let chat = match request["action"].as_str() {
            // The page's answer to a tool call the agent made.
            Some("tool") => {
                if let Some(tell) = calls.borrow_mut().remove(&id) {
                    let _ = tell.send(said(&request["reply"]));
                }
                return;
            }
            Some("stop") => {
                if let Some(unit) = pending.take() {
                    stop(unit);
                }
                tools.take();
                busy.set(false);
                return;
            }
            Some("ask") if !busy.get() => true,
            Some("usage" | "scan") if !loading.replace(true) => false,
            _ => return,
        };
        // Only the desktop names the socket. A page cannot point an agent elsewhere.
        if let Some(fields) = request.as_object_mut() {
            fields.remove("socket");
        }
        let unit = format!("clbr-assistant-{}.service", glib::uuid_string_random());
        if chat {
            pending.replace(Some(unit.clone()));
            busy.set(true);
            let agent: String = request["agent"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(20)
                .collect();
            let made = weak
                .upgrade()
                .and_then(|view| Tools::open(&view, &calls, &next, &agent));
            if let Some(path) = made.as_ref().and_then(|made| made.path.to_str()) {
                request["socket"] = path.into();
            }
            tools.replace(made);
        }
        let raw = request.to_string();
        // A person may take a while to answer what the agent asks to change.
        let limit = if chat {
            "RuntimeMaxSec=620"
        } else {
            "RuntimeMaxSec=125"
        };
        let (busy, pending, loading, weak) =
            (busy.clone(), pending.clone(), loading.clone(), weak.clone());
        let tools = tools.clone();
        glib::spawn_future_local(async move {
            let name = unit.clone();
            let result =
                gio::spawn_blocking(move || crate::helper::run("assistant.py", limit, &name, &raw))
                    .await
                    .ok()
                    .flatten();
            if chat {
                if pending.borrow().as_ref() != Some(&unit) {
                    return;
                }
                pending.take();
                tools.take();
                busy.set(false);
            } else {
                loading.set(false);
            }
            let Some(view) = weak.upgrade() else { return };
            let message =
                result.unwrap_or_else(|| json!({"error":"Assistant could not start its helper."}));
            let script = format!("window.assistantReply?.({id}, {message})");
            view.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_plain_result_counts_as_done() {
        assert_eq!(
            said(&json!({"ok": {"theme":"flat"}})),
            json!({"ok": {"theme":"flat"}})
        );
        assert_eq!(said(&json!({"ok": null})), json!({"ok": null}));
        assert_eq!(
            said(&json!({"error": "Not now."})),
            json!({"error": "Not now."})
        );
        for odd in [json!(null), json!({}), json!({"error": 7}), json!("ok")] {
            assert_eq!(said(&odd), json!({"error": OVER}), "{odd}");
        }
        let long = said(&json!({"error": "x".repeat(5000)}));
        assert_eq!(long["error"].as_str().unwrap().len(), 600);
    }

    #[test]
    fn the_record_names_the_agent_the_tool_and_how_it_ended() {
        let call = json!({"name":"theme_set","input":{"theme":"flat"}});
        let done = entry(7, "claude", &call, &json!({"ok": {}})).unwrap();
        assert_eq!(
            done,
            json!({"time":7,"agent":"claude","tool":"theme_set","input":{"theme":"flat"},"done":true})
        );
        let refused = entry(
            8,
            "codex",
            &call,
            &json!({"error":"The person said not now."}),
        )
        .unwrap();
        assert_eq!(refused["done"], false);
        assert_eq!(refused["why"], "The person said not now.");
        // Reading the list of tools changes nothing and is not written.
        assert_eq!(
            entry(9, "claude", &json!({"list":true}), &json!({"ok": []})),
            None
        );
    }
}
