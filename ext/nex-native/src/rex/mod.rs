//! Client for an original Rex server. The workspace sees the same messages
//! as it does for a local Nex connection.
mod cli;
mod model;
mod requests;
mod terminal;
mod wire;

#[cfg(all(test, unix))]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nex_core::client::ClientEvent;
use nex_core::proto::*;
use serde_json::{Value, json};
use url::Url;

use model::{Ids, text};
use wire::{Result, TERMINAL};

enum Control {
    Direct(Url, Box<wire::Control>),
    Cli(cli::Cli),
}

impl Control {
    fn call(&mut self, method: &str, payload: Value) -> Result<Value> {
        match self {
            Self::Direct(_, wire) => wire.call(method, payload),
            Self::Cli(cli) => cli.call(method, payload),
        }
    }

    fn send(&mut self, method: &str, payload: Value) -> Result<()> {
        match self {
            Self::Direct(_, wire) => wire.send(method, payload).map(drop),
            Self::Cli(cli) => cli.call(method, payload).map(drop),
        }
    }
}

pub(crate) struct Connection {
    tx: Sender<ClientMsg>,
    next_id: AtomicU64,
    pub info: ServerInfo,
}

impl Connection {
    pub fn connect(address: String, sink: impl Fn(ClientEvent) + Send + Sync + 'static) -> Result<Self> {
        let (host_name, mut control) = if let Some(cli) = cli::Cli::parse(&address)? {
            (cli.0.clone(), Control::Cli(cli))
        } else {
            let base = wire::endpoint(&address)?;
            let wire = wire::Control::connect(&base)?;
            (
                base.host_str().unwrap_or_default().to_owned(),
                Control::Direct(base, Box::new(wire)),
            )
        };
        let hello = control.call(
            "session.bootstrap",
            json!({ "event_scope": "all", "attach_session_ids": [] }),
        )?;
        let status = &hello["server_status"];
        let version = control
            .call("server.version", json!({}))
            .ok()
            .and_then(|reply| text(&reply["version"]))
            .unwrap_or_else(|| "Rex".into());
        let info = ServerInfo {
            version,
            protocol: match &control {
                Control::Direct(_, wire) => wire.revision,
                Control::Cli(_) => status["api_revision"].as_u64().unwrap_or_default() as u32,
            },
            pid: 0,
            host_name,
            os: String::new(),
            started_at: 0,
            address,
            default_shell: String::new(),
            clients: 0,
        };
        let order = model::sessions(&hello["attach_all"]["sessions"]);
        let refresh = order.iter().map(|(id, _)| id.clone()).collect();
        let mut worker = Worker {
            control,
            sink: Arc::new(sink),
            info: info.clone(),
            ids: Ids::default(),
            model: Model {
                version: 1,
                ..Model::default()
            },
            metadata: HashMap::new(),
            views: HashMap::new(),
            activity: HashMap::new(),
            order,
            refresh,
            refresh_list: false,
            attached: HashSet::new(),
            streams: HashMap::new(),
        };
        worker.info.pid = status["pid"].as_u64().unwrap_or_default() as u32;
        let info = worker.info.clone();
        let (tx, rx) = channel();
        thread::Builder::new()
            .name("rex-control".into())
            .spawn(move || {
                let result = worker.run(&rx);
                worker.streams.clear();
                (worker.sink)(ClientEvent::Closed(result.err()));
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            info,
            next_id: AtomicU64::new(1),
        })
    }

    pub fn send(&self, msg: ClientMsg) {
        let _ = self.tx.send(msg);
    }

    pub fn request(&self, request: Request) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send(ClientMsg::Request { id, request });
        id
    }
}

type Sink = Arc<dyn Fn(ClientEvent) + Send + Sync>;

struct StreamJob {
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    retry: Instant,
}

impl Drop for StreamJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Worker {
    control: Control,
    sink: Sink,
    info: ServerInfo,
    ids: Ids,
    model: Model,
    metadata: HashMap<PaneId, PaneInfo>,
    views: HashMap<String, Value>,
    activity: HashMap<SessionId, u64>,
    order: Vec<(String, String)>,
    refresh: HashSet<String>,
    refresh_list: bool,
    attached: HashSet<String>,
    streams: HashMap<PaneId, StreamJob>,
}

impl Worker {
    fn emit(&self, msg: ServerMsg) {
        (self.sink)(ClientEvent::Message(msg));
    }

    fn run(&mut self, rx: &Receiver<ClientMsg>) -> Result<()> {
        self.refresh_model()?;
        self.model = model::translate(
            &mut self.ids,
            &self.order,
            &self.views,
            &mut self.metadata,
            &self.model,
            &self.activity,
        );
        self.emit(ServerMsg::Model(self.model.clone()));
        let mut next_sync = Instant::now() + Duration::from_secs(3);
        loop {
            let mut batch = rx.try_iter().take(32).peekable();
            while let Some(mut msg) = batch.next() {
                // Combine queued keystrokes for the same pane into one CLI call.
                if let (Control::Cli(_), ClientMsg::Input { pane, data }) = (&self.control, &mut msg) {
                    while matches!(batch.peek(), Some(ClientMsg::Input { pane: id, .. }) if id == pane) {
                        if let Some(ClientMsg::Input { data: more, .. }) = batch.next() {
                            data.extend(more);
                        }
                    }
                }
                self.handle(msg)?;
            }
            match rx.try_recv() {
                Ok(msg) => self.handle(msg)?,
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
            if let Control::Direct(_, wire) = &mut self.control {
                for _ in 0..64 {
                    if !wire.poll()? {
                        break;
                    }
                }
                let events = std::mem::take(&mut wire.events);
                self.events(events);
            } else {
                if Instant::now() >= next_sync || self.refresh_list || !self.refresh.is_empty() {
                    self.sync_cli()?;
                    self.publish();
                    next_sync = Instant::now() + Duration::from_secs(3);
                }
                thread::sleep(wire::READ_INTERVAL);
            }
            if self.refresh_list || !self.refresh.is_empty() {
                self.refresh_model()?;
                self.publish();
            }
            self.poll_streams();
        }
    }

    fn refresh_model(&mut self) -> Result<()> {
        if std::mem::take(&mut self.refresh_list) {
            let list = self.control.call("session.list", json!({}))?;
            self.order = model::sessions(&list["sessions"]);
            self.views.retain(|id, _| self.order.iter().any(|(key, _)| key == id));
            self.attached.retain(|id| self.order.iter().any(|(key, _)| key == id));
        }
        let dirty = std::mem::take(&mut self.refresh);
        let sessions: Vec<String> = self.order.iter().map(|(key, _)| key.clone()).collect();
        for key in sessions {
            let result = if !self.attached.contains(&key) {
                self.attach_session(&key)
            } else if dirty.contains(&key) {
                self.control
                    .call("session.view", json!({ "session_id": key }))
                    .map(|view| {
                        self.views.insert(key.clone(), view);
                    })
            } else {
                continue;
            };
            match result {
                // A session can disappear between listing and reading it.
                Err(error) if error.contains("(session_not_found)") => self.refresh_list = true,
                result => result?,
            }
        }
        Ok(())
    }

    fn publish(&mut self) {
        let mut model = model::translate(
            &mut self.ids,
            &self.order,
            &self.views,
            &mut self.metadata,
            &self.model,
            &self.activity,
        );
        if model == self.model {
            return;
        }
        model.version += 1;
        self.streams.retain(|pane, _| model.pane(*pane).is_some());
        self.model = model;
        self.emit(ServerMsg::Model(self.model.clone()));
    }

    // CLI calls are independent connections. Fetch all known views in a
    // single round trip, then resolve sessions created since the last sync.
    fn sync_cli(&mut self) -> Result<()> {
        let ids = self.order.iter().map(|(id, _)| id).collect::<Vec<_>>();
        let reply = self.control.call(
            "session.bootstrap",
            json!({"event_scope":"all", "attach_session_ids":ids}),
        )?;
        self.order = model::sessions(&reply["attach_all"]["sessions"]);
        self.views.clear();
        self.attached.clear();
        for row in model::items(&reply["attached_sessions"]) {
            if let Some(id) = text(&row["session"]["session_id"]) {
                self.views.insert(id.clone(), row["view"].clone());
                self.attached.insert(id);
            }
        }
        self.refresh_list = false;
        self.refresh.clear();
        self.refresh_model()
    }

    fn events(&mut self, events: impl IntoIterator<Item = Value>) {
        let mut changed = false;
        for event in events {
            match event["type"].as_str() {
                Some("session_created" | "session_destroyed" | "session_moved") => self.refresh_list = true,
                Some("session_event") => {
                    let payload = &event["payload"];
                    let Some(session) = payload["session_id"].as_str() else {
                        continue;
                    };
                    let event = &payload["event"];
                    match event["type"].as_str() {
                        Some("session_view_changed" | "session_label_changed") => {
                            self.refresh.insert(session.to_owned());
                        }
                        Some("block_event") => changed |= self.block_event(&event["payload"]),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if changed {
            self.publish();
        }
    }

    fn block_event(&mut self, event: &Value) -> bool {
        let Some(id) = event["block_id"].as_str().and_then(|id| self.ids.find(id)) else {
            return false;
        };
        let Some(pane) = self.metadata.get_mut(&id) else {
            return false;
        };
        let payload = &event["payload"];
        match event["name"].as_str() {
            Some("process_changed") => {
                let foreground = &payload["foreground"];
                pane.program = text(&foreground["script"])
                    .or_else(|| text(&foreground["argv0"]))
                    .or_else(|| text(&foreground["name"]))
                    .unwrap_or_default();
                pane.cwd = text(&foreground["cwd"]).unwrap_or_default();
            }
            Some("size_changed") => {
                pane.cols = payload["columns"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .unwrap_or(pane.cols);
                pane.rows = payload["rows"]
                    .as_u64()
                    .and_then(|n| u16::try_from(n).ok())
                    .unwrap_or(pane.rows);
            }
            Some("title_changed") => pane.title = text(&payload["title"]).unwrap_or_default(),
            _ => return false,
        }
        true
    }

    fn handle(&mut self, msg: ClientMsg) -> Result<()> {
        match msg {
            ClientMsg::Request { id, request } => {
                let reply = self.request(request).unwrap_or_else(Reply::Error);
                self.emit(ServerMsg::Reply { id, reply });
            }
            ClientMsg::Attach { pane } => {
                if self.model.pane(pane).is_some() && !self.streams.contains_key(&pane) {
                    self.open_stream(pane);
                }
            }
            ClientMsg::Detach { pane } => {
                self.streams.remove(&pane);
            }
            ClientMsg::Input { pane, data } => {
                if let Ok(mut args) = self.pane_args(pane) {
                    args["method"] = json!("write");
                    args["args"] = json!({ "data": String::from_utf8_lossy(&data) });
                    self.control.send("block.method", args)?;
                    if matches!(self.control, Control::Cli(_))
                        && let Some(stream) = self.streams.get(&pane).and_then(|job| job.thread.as_ref())
                    {
                        stream.thread().unpark();
                    }
                }
            }
            ClientMsg::Resize { pane, cols, rows } => {
                if let Ok(mut args) = self.pane_args(pane) {
                    args["method"] = json!("resize");
                    args["args"] = json!({ "columns": cols, "rows": rows });
                    self.control.send("block.method", args)?;
                }
            }
            ClientMsg::Hello { .. } | ClientMsg::Ping { .. } => {}
        }
        Ok(())
    }

    fn attach_session(&mut self, session: &str) -> Result<()> {
        if !self.attached.contains(session) {
            let args = json!({ "session_id": session });
            let view = match &mut self.control {
                Control::Cli(cli) => cli.call("session.view", args)?,
                Control::Direct(_, wire) => wire.call("session.attach", args)?["view"].clone(),
            };
            self.views.insert(session.to_owned(), view);
            self.attached.insert(session.to_owned());
        }
        Ok(())
    }

    fn open_stream(&mut self, pane: PaneId) {
        let cancel = Arc::new(AtomicBool::new(false));
        let thread = self
            .start_stream(pane, cancel.clone())
            .map_err(|error| {
                log::warn!("Rex terminal {pane}: {error}");
            })
            .ok();
        self.streams.insert(
            pane,
            StreamJob {
                cancel,
                thread,
                retry: Instant::now() + Duration::from_secs(2),
            },
        );
    }

    fn start_stream(&mut self, pane: PaneId, cancel: Arc<AtomicBool>) -> Result<JoinHandle<()>> {
        let mut args = self.pane_args(pane)?;
        let session = args["session_id"]
            .as_str()
            .ok_or("No Rex session for this pane.")?
            .to_owned();
        self.attach_session(&session)?;
        let base = match &self.control {
            Control::Direct(base, _) => base.clone(),
            Control::Cli(cli) => {
                let cli = cli.clone();
                let sink = self.sink.clone();
                return thread::Builder::new()
                    .name("rex-cli-terminal".into())
                    .spawn(move || {
                        if let Err(error) = cli.run(args, pane, &cancel, |msg| {
                            if !cancel.load(Ordering::Relaxed) {
                                sink(ClientEvent::Message(msg));
                            }
                        }) {
                            log::warn!("Rex CLI terminal {pane}: {error}");
                        }
                    })
                    .map_err(|e| e.to_string());
            }
        };
        args["data_ref_id"] = json!("terminal");
        args["subprotocol"] = json!(TERMINAL);
        let ticket = self.control.call("data.connect", args)?;
        let ticket = text(&ticket["ticket"]).ok_or("Rex did not send a terminal ticket.")?;
        let sink = self.sink.clone();
        thread::Builder::new()
            .name("rex-terminal".into())
            .spawn(move || {
                if let Err(error) = terminal::run(base, ticket, pane, &cancel, |msg| {
                    if !cancel.load(Ordering::Relaxed) {
                        sink(ClientEvent::Message(msg));
                    }
                }) && !cancel.load(Ordering::Relaxed)
                {
                    log::warn!("Rex terminal {pane}: {error}");
                }
            })
            .map_err(|e| e.to_string())
    }

    fn poll_streams(&mut self) {
        let restart = self.streams.iter().find_map(|(pane, job)| {
            (job.retry <= Instant::now() && job.thread.as_ref().is_none_or(JoinHandle::is_finished)).then_some(*pane)
        });
        if let Some(pane) = restart {
            self.streams.remove(&pane);
            self.open_stream(pane);
        }
    }

    fn pane_args(&self, pane: PaneId) -> Result<Value> {
        let (session, _) = self.model.tab_of_pane(pane).ok_or("The Rex pane closed.")?;
        Ok(json!({ "session_id": self.ids.name(session.id)?, "block_id": self.ids.name(pane)? }))
    }
}
