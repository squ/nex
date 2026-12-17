//! Rex streams one Ghostty snapshot followed by VT output and private APCs.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nex_core::proto::{MAX_FRAME, PaneEvent, PaneId, ServerMsg};
use serde_json::Value;
use tungstenite::Message;
use url::Url;

use super::wire::{self, Result, TERMINAL};

const MAGIC: &[u8] = b"GHOSTSNP\x01\x00";
const APC: &[u8] = b"\x1b_rex1;";
const END: &[u8] = b"\x1b\\";

pub(super) fn run(base: Url, ticket: String, pane: PaneId, stop: &AtomicBool, emit: impl Fn(ServerMsg)) -> Result<()> {
    let ticket = URL_SAFE_NO_PAD.decode(ticket).map_err(|e| e.to_string())?;
    if ticket.len() != 16 {
        return Err("Invalid Rex terminal ticket.".into());
    }
    let mut socket = wire::open(&base, "data", TERMINAL)?;
    let mut hello = vec![1];
    hello.extend(ticket);
    socket.send(Message::Binary(hello.into())).map_err(|e| e.to_string())?;

    let deadline = Instant::now() + Duration::from_secs(5);
    let nonce = loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("Timed out opening the Rex terminal stream.".into());
        }
        if let Some(Message::Binary(reply)) = wire::read(&mut socket)? {
            if reply.len() != 32 || reply[0] != 0x81 {
                return Err("Rex refused the terminal stream.".into());
            }
            break u64::from_le_bytes(reply[24..32].try_into().unwrap()).to_string();
        }
    };

    let mut decoder = Stream {
        pane,
        prefix: [APC, nonce.as_bytes(), b";"].concat(),
        bytes: Vec::new(),
        record: MAGIC.len(),
    };
    let mut snapshot_deadline = Instant::now() + Duration::from_secs(5);
    while !stop.load(Ordering::Relaxed) {
        if let Some(Message::Binary(bytes)) = wire::read(&mut socket)? {
            decoder.push(&bytes, &emit)?;
            snapshot_deadline = Instant::now() + Duration::from_secs(5);
        } else if decoder.record > 0 && Instant::now() >= snapshot_deadline {
            return Err("Timed out waiting for the Rex terminal snapshot.".into());
        }
    }
    Ok(())
}

struct Stream {
    pane: PaneId,
    prefix: Vec<u8>,
    bytes: Vec<u8>,
    // The next Ghostty record, or zero after the FINISH record.
    record: usize,
}

impl Stream {
    fn push(&mut self, bytes: &[u8], emit: &impl Fn(ServerMsg)) -> Result<()> {
        self.bytes.extend_from_slice(bytes);
        if self.record > 0 && !self.snapshot(emit)? {
            return Ok(());
        }
        self.output(emit);
        Ok(())
    }

    fn snapshot(&mut self, emit: &impl Fn(ServerMsg)) -> Result<bool> {
        if self.bytes.len() < MAGIC.len() {
            return Ok(false);
        }
        if !self.bytes.starts_with(MAGIC) || self.bytes.len() > MAX_FRAME {
            return Err("The Rex terminal sent an unsupported or oversized Ghostty snapshot.".into());
        }
        while let Some(header) = self.bytes.get(self.record..self.record + 10) {
            let tag = u16::from_le_bytes(header[..2].try_into().unwrap());
            let size = u32::from_le_bytes(header[2..6].try_into().unwrap()) as usize;
            if size > MAX_FRAME - self.record - 10 {
                return Err("The Rex terminal snapshot is too large.".into());
            }
            let end = self.record + 10 + size;
            if end > self.bytes.len() {
                return Ok(false);
            }
            self.record = end;
            if tag == 6 {
                // Nex normally reads the dimensions from the decoded terminal.
                // The first record begins with columns and rows in snapshot v1.
                let Some(size) = self.bytes.get(20..24).filter(|_| end >= 24) else {
                    return Err("Invalid Rex terminal snapshot.".into());
                };
                let cols = u16::from_le_bytes(size[..2].try_into().unwrap()).max(1);
                let rows = u16::from_le_bytes(size[2..].try_into().unwrap()).max(1);
                let data = self.bytes.drain(..end).collect();
                self.record = 0;
                emit(ServerMsg::Snapshot {
                    pane: self.pane,
                    cols,
                    rows,
                    data,
                });
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn output(&mut self, emit: &impl Fn(ServerMsg)) {
        while !self.bytes.is_empty() {
            let at = self
                .bytes
                .windows(self.prefix.len())
                .position(|bytes| bytes == self.prefix);
            let Some(at) = at else {
                let keep = (1..self.prefix.len().min(self.bytes.len() + 1))
                    .rev()
                    .find(|&size| self.bytes.ends_with(&self.prefix[..size]))
                    .unwrap_or_default();
                self.emit_bytes(self.bytes.len() - keep, emit);
                break;
            };
            self.emit_bytes(at, emit);
            let payload = &self.bytes[self.prefix.len()..];
            let Some(last) = payload.windows(END.len()).position(|bytes| bytes == END) else {
                // A malformed APC must not accumulate a terminal's output.
                if payload.len() > 64 * 1024 {
                    self.emit_bytes(self.prefix.len(), emit);
                    continue;
                }
                break;
            };
            if let Ok(event) = serde_json::from_slice::<Value>(&payload[..last]) {
                self.apc(event, emit);
            }
            self.bytes.drain(..self.prefix.len() + last + END.len());
        }
    }

    fn emit_bytes(&mut self, size: usize, emit: &impl Fn(ServerMsg)) {
        if size > 0 {
            emit(ServerMsg::Output {
                pane: self.pane,
                data: self.bytes.drain(..size).collect(),
            });
        }
    }

    fn apc(&self, value: Value, emit: &impl Fn(ServerMsg)) {
        let pane = self.pane;
        match value["type"].as_str() {
            Some("resize") => {
                let cols = value["cols"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .filter(|&n| n > 0);
                let rows = value["rows"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .filter(|&n| n > 0);
                if let (Some(cols), Some(rows)) = (cols, rows) {
                    emit(ServerMsg::Resized { pane, cols, rows });
                }
            }
            Some("child_exited") => {
                let code = value["exit_code"]
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .unwrap_or(-1);
                emit(ServerMsg::Event {
                    pane,
                    event: PaneEvent::Exited { code },
                });
            }
            _ => {}
        }
    }
}
