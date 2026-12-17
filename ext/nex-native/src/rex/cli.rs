//! Use the logged-in user's Rex CLI as the transport. Only the host label
//! crosses the settings boundary. Rex owns device keys and host resolution.
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nex_core::emu::Emulator;
use nex_core::proto::{PaneId, ServerMsg};
use serde_json::{Value, json};

use super::wire::Result;

#[derive(Clone)]
pub(super) struct Cli(pub String);

impl Cli {
    pub fn parse(address: &str) -> Result<Option<Self>> {
        let Some(label) = address.strip_prefix("rex://") else {
            return Ok(None);
        };
        if label.is_empty()
            || label.eq_ignore_ascii_case("pair")
            || label.starts_with(['-', '.'])
            || label.trim() != label
            || label.chars().count() > 64
            || !label.chars().all(|c| c.is_alphanumeric() || " ._-'’".contains(c))
        {
            return Err("Use rex:// followed by a saved Rex host label.".into());
        }
        Ok(Some(Self(label.to_owned())))
    }

    fn command(&self) -> Command {
        let mut command = Command::new("rex");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        command.env_remove("REX_BLOCK").env_remove("REX_SERVER").args([
            "-S",
            &self.0,
            "--timeout",
            "10s",
            "--color",
            "never",
        ]);
        command
    }

    pub fn call(&self, method: &str, payload: Value) -> Result<Value> {
        // The CLI automatically attaches for methods with a session_id.
        // Passing JSON on stdin also keeps keystrokes out of process listings.
        let mut child = self
            .command()
            .args(["api", "call", method, "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("Cannot start rex. Check that Rex is on PATH. {e}"))?;
        let written = child.stdin.take().unwrap().write_all(payload.to_string().as_bytes());
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            return Err(format!(
                "Rex host {} ({method}): {}",
                self.0,
                error.lines().next().unwrap_or("request failed")
            ));
        }
        written.map_err(|e| e.to_string())?;
        if output.stdout.is_empty() {
            return Ok(json!({}));
        }
        serde_json::from_slice(&output.stdout).map_err(|e| format!("Invalid Rex {method} reply: {e}"))
    }

    fn capture(&self, target: &Value) -> Result<String> {
        let mut args = target.clone();
        args["method"] = json!("format");
        args["args"] = json!({"format":"vt","extra_cursor":true,"extra_style":true,
            "extra_modes":true,"extra_kitty_keyboard":true,"extra_keyboard":true});
        match self.call("block.method", args) {
            Ok(reply) => reply["content"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "Missing Rex terminal content".into()),
            // rex capture handles multi-part scrollback in one CLI connection.
            Err(e) if e.contains("too_large") || e.contains("too large") => {
                let out = self
                    .command()
                    .args([
                        "capture",
                        "--format=vt",
                        "-s",
                        target["session_id"].as_str().unwrap(),
                        "-b",
                        target["block_id"].as_str().unwrap(),
                    ])
                    .output()
                    .map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err(e);
                }
                let mut data = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
                if data.ends_with('\n') {
                    data.pop();
                }
                Ok(data)
            }
            Err(e) => Err(e),
        }
    }

    pub fn run(&self, target: Value, pane: PaneId, stop: &AtomicBool, emit: impl Fn(ServerMsg)) -> Result<()> {
        let mut previous = None;
        let mut size = (80, 24);
        let mut next_size = Instant::now();
        let mut delay = 100;
        while !stop.load(Ordering::Relaxed) {
            if Instant::now() >= next_size {
                let mut args = target.clone();
                args["method"] = json!("size");
                let reply = self.call("block.method", args)?;
                let dimension = |key: &str| {
                    reply[key]
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .filter(|n| *n > 0)
                };
                size = (dimension("columns").unwrap_or(80), dimension("rows").unwrap_or(24));
                next_size = Instant::now() + Duration::from_secs(2);
            }
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let frame = (size, self.capture(&target)?);
            if previous.as_ref() != Some(&frame) {
                // Captures are complete VT redraws, never append them to old scrollback.
                let (cols, rows) = size;
                let mut emu = Emulator::new(cols, rows, crate::store::SCROLLBACK);
                emu.feed(frame.1.as_bytes());
                emit(ServerMsg::Snapshot {
                    pane,
                    cols,
                    rows,
                    data: emu.snapshot(),
                });
                previous = Some(frame);
                delay = 100;
            } else {
                delay = (delay * 2).min(800);
            }
            thread::park_timeout(Duration::from_millis(delay));
        }
        Ok(())
    }
}

#[test]
fn accepts_only_saved_host_labels() {
    assert_eq!(Cli::parse("rex://Studio-1").unwrap().unwrap().0, "Studio-1");
    assert_eq!(Cli::parse("rex://工作 Mac").unwrap().unwrap().0, "工作 Mac");
    for url in [
        "rex://",
        "rex://pair",
        "rex://pair?t=secret",
        "rex://-S",
        "rex://x:7",
        "rex://a/b",
    ] {
        assert!(Cli::parse(url).is_err());
    }
}
