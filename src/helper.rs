//! Trusted desktop helpers. The script and unit settings come only from Rust.
use crate::place;
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};

pub(crate) fn run(script: &str, limit: &str, unit: &str, data: &str) -> Option<Value> {
    let helper = place::programs()?.join(script);
    // The desktop keeps its private network. A short-lived user service
    // runs the bundled helper. All input travels on pipes, never argv.
    let mut process = Command::new("/usr/bin/systemd-run")
        .args([
            "--user",
            "--quiet",
            "--wait",
            "--collect",
            "--pipe",
            "--unit",
            unit,
            "-p",
            limit,
            "-p",
            "TimeoutStopSec=2",
            "-p",
            "NoNewPrivileges=yes",
            "-p",
            "UMask=0077",
            "/usr/bin/python3",
            "-I",
        ])
        .arg(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let sent = process.stdin.take()?.write_all(data.as_bytes());
    let result = process.wait_with_output().ok()?;
    sent.ok()?;
    result.status.success().then_some(())?;
    serde_json::from_slice(&result.stdout).ok()
}
