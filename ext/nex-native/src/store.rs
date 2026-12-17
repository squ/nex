//! The app's side of the connection, on the engine thread.
//!
//! The connection's reader thread hands every message to a channel; one
//! task drains it, applies the model to a signal TSX reads, and feeds each
//! terminal's bytes to that terminal's emulator. Terminals redraw at most
//! once a display frame however much output arrives: a pane marked dirty
//! has its revision bumped on the next frame.
//!
//! Terminal bytes never reach JavaScript.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use nsh_core::JsonValue;
use nsh_core::prelude::*;
use nex_core::client::{self, ClientEvent, Connection, Origin};
use nex_core::emu::{EmuEvent, Emulator};

use crate::paint::{CursorPaint, Highlights, Renderer, RowPaint, Theme};
use crate::rows::{Drawn, place};
use nex_core::proto::*;
use serde::Serialize;

/// Lines of scrollback a client keeps per terminal.
pub const SCROLLBACK: usize = 10_000;

/// The connection's state, as TSX sees it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// `idle`, `connecting`, `connected`, `disconnected`.
    pub state: String,
    pub message: Option<String>,
    /// `running` (found), `spawned` (started `nexd`), `embedded`, or `remote`.
    pub origin: Option<String>,
    pub address: Option<String>,
    pub client_id: Option<u64>,
    pub server: Option<ServerInfo>,
    /// How many times the connection was made (reconnects count).
    pub generation: u32,
}

/// One terminal as this client shows it.
pub struct PaneTerm {
    pub id: PaneId,
    /// The store's owner: the rows' signals outlive any one view.
    owner: Owner,
    pub emu: RefCell<Emulator>,
    /// libghostty's render state for this terminal's view: which rows
    /// changed since the last frame.
    pub renderer: RefCell<Renderer>,
    /// What each screen row shows and the canvas it is on, top to bottom.
    rows: RefCell<Vec<(Drawn, RowSlot)>>,
    /// Canvases of a screen that had more rows, for when it grows again.
    spare: RefCell<Vec<RowSlot>>,
    /// The canvases, in the order they were made.
    pub slots: Signal<Vec<RowSlot>>,
    /// The place on the strip of canvases ([`crate::rows`]) that is the
    /// screen's first row.
    pub top: Signal<i32>,
    /// The paint of the cursor's row.
    pub cursor_row: Signal<Rc<RowPaint>>,
    pub cols: Signal<u16>,
    pub cursor: Signal<CursorPaint>,
    /// (rows scrolled back from the bottom, scrollback rows, screen rows).
    pub scroll: Signal<(usize, usize, usize)>,
    /// The colours rows resolve with (the view's theme).
    pub theme: RefCell<Rc<Theme>>,
    /// Search highlights on screen.
    pub highlights: RefCell<Highlights>,
    /// The next frame rebuilds every row (a new theme, a snapshot).
    pub full: Cell<bool>,
    /// Bumped (once a frame at most) when what the terminal shows changed.
    pub rev: Signal<u64>,
    /// The snapshot arrived: before it, nothing is drawn.
    pub ready: Signal<bool>,
    pub attached: Cell<bool>,
    /// The size last asked of the server, so it is sent once.
    pub requested: Cell<(u16, u16)>,
    /// The title the program set (OSC 0/2).
    pub title: RefCell<String>,
}

/// One canvas of a terminal: the row drawn on it and where it lies on the
/// strip. It keeps its identity while the rows move.
#[derive(Clone, Copy)]
pub struct RowSlot {
    pub id: u64,
    pub paint: Signal<Rc<RowPaint>>,
    pub at: Signal<i32>,
}

impl PartialEq for RowSlot {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl RowSlot {
    fn new(paint: Rc<RowPaint>, at: i32) -> Self {
        thread_local! {
            static NEXT: Cell<u64> = const { Cell::new(0) };
        }
        RowSlot { id: NEXT.replace(NEXT.get() + 1), paint: signal(paint), at: signal(at) }
    }
}

/// How far the strip of canvases grows before it starts anew: places on it
/// are points in `f32`, exact only up to a size.
const STRIP: i32 = 1 << 14;

enum ServerConnection {
    Local(Connection, Origin),
    Remote(crate::rex::Connection),
}

impl ServerConnection {
    fn client_id(&self) -> ClientId {
        match self {
            Self::Local(conn, _) => conn.client_id,
            Self::Remote(_) => 1,
        }
    }

    fn info(&self) -> &ServerInfo {
        match self {
            Self::Local(conn, _) => &conn.info,
            Self::Remote(conn) => &conn.info,
        }
    }

    fn origin(&self) -> &'static str {
        match self {
            Self::Local(_, Origin::Running) => "running",
            Self::Local(_, Origin::Spawned) => "spawned",
            Self::Local(_, Origin::Embedded) => "embedded",
            Self::Remote(_) => "remote",
        }
    }

    fn send(&self, msg: ClientMsg) {
        match self {
            Self::Local(conn, _) => { conn.send(msg); }
            Self::Remote(conn) => conn.send(msg),
        }
    }

    fn request(&self, request: Request) -> u64 {
        match self {
            Self::Local(conn, _) => conn.request(request),
            Self::Remote(conn) => conn.request(request),
        }
    }
}

pub struct Store {
    conn: RefCell<Option<ServerConnection>>,
    target: RefCell<Option<String>>,
    attempt: Cell<u32>,
    pub status: Signal<Status>,
    pub model: Signal<JsonValue>,
    pub raw: RefCell<Model>,
    terms: RefCell<HashMap<PaneId, Rc<PaneTerm>>>,
    replies: RefCell<HashMap<u64, oneshot::Sender<Reply>>>,
    listeners: RefCell<Vec<(u64, Callback<JsonValue>)>>,
    next_listener: Cell<u64>,
    dirty: RefCell<HashSet<PaneId>>,
    frame_pending: Cell<bool>,
    owner: Owner,
    generation: Cell<u32>,
}

thread_local! {
    static STORE: RefCell<Option<Rc<Store>>> = const { RefCell::new(None) };
}

/// The store, made on first use (in the reactive runtime).
pub fn store() -> Rc<Store> {
    if let Some(s) = STORE.with_borrow(|s| s.clone()) {
        return s;
    }
    let owner = Owner::detached();
    let s = owner.run(|| {
        Rc::new(Store {
            conn: RefCell::new(None),
            target: RefCell::new(None),
            attempt: Cell::new(0),
            status: signal(Status { state: "idle".into(), ..Status::default() }),
            model: signal(JsonValue::Null),
            raw: RefCell::new(Model::default()),
            terms: RefCell::new(HashMap::new()),
            replies: RefCell::new(HashMap::new()),
            listeners: RefCell::new(Vec::new()),
            next_listener: Cell::new(1),
            dirty: RefCell::new(HashSet::new()),
            frame_pending: Cell::new(false),
            owner,
            generation: Cell::new(0),
        })
    });
    STORE.with_borrow_mut(|slot| *slot = Some(s.clone()));
    s
}

impl Store {
    pub fn connected(&self) -> bool {
        self.conn.borrow().is_some()
    }

    pub fn client_id(&self) -> Option<ClientId> {
        self.conn.borrow().as_ref().map(ServerConnection::client_id)
    }

    pub fn send(&self, msg: ClientMsg) {
        if let Some(c) = self.conn.borrow().as_ref() {
            crate::stats::outgoing(&msg);
            c.send(msg);
        }
    }

    /// Sends `request`; resolves with its reply (an error when the
    /// connection is gone).
    pub async fn request(self: &Rc<Self>, request: Request) -> Reply {
        let (tx, rx) = oneshot::channel();
        {
            let conn = self.conn.borrow();
            let Some(c) = conn.as_ref() else {
                return Reply::Error("Not connected to the Nex server.".into());
            };
            let id = crate::stats::request(|request| c.request(request), request);
            self.replies.borrow_mut().insert(id, tx);
        }
        rx.await.unwrap_or_else(|_| Reply::Error("The connection closed before the server answered.".into()))
    }

    /// The terminal of `pane`, made (and attached) on first use.
    pub fn term(&self, pane: PaneId) -> Rc<PaneTerm> {
        if let Some(t) = self.terms.borrow().get(&pane) {
            return t.clone();
        }
        let (cols, rows) = self
            .raw
            .borrow()
            .pane(pane)
            .map(|p| (p.cols, p.rows))
            .unwrap_or((80, 24));
        let t = self.owner.run(|| {
            Rc::new(PaneTerm {
                id: pane,
                owner: self.owner,
                emu: RefCell::new(Emulator::new(cols, rows, SCROLLBACK)),
                renderer: RefCell::new(Renderer::new()),
                rows: RefCell::new(Vec::new()),
                spare: RefCell::new(Vec::new()),
                slots: signal(Vec::new()),
                top: signal(0),
                cursor_row: signal(Rc::new(RowPaint::default())),
                cols: signal(cols),
                cursor: signal(CursorPaint::default()),
                scroll: signal((0, 0, rows as usize)),
                theme: RefCell::new(Rc::new(Theme::default())),
                highlights: RefCell::new(Vec::new()),
                full: Cell::new(true),
                rev: signal(0),
                ready: signal(false),
                attached: Cell::new(false),
                requested: Cell::new((0, 0)),
                title: RefCell::new(String::new()),
            })
        });
        self.terms.borrow_mut().insert(pane, t.clone());
        self.attach(&t);
        t
    }

    fn attach(&self, t: &PaneTerm) {
        if !t.attached.get() && self.connected() {
            t.attached.set(true);
            self.send(ClientMsg::Attach { pane: t.id });
        }
    }

    /// Asks the server to show `pane` at `cols` × `rows` (the owner's size
    /// applies; the reply comes as `Resized`).
    pub fn request_size(&self, t: &PaneTerm, cols: u16, rows: u16) {
        if t.requested.get() == (cols, rows) {
            return;
        }
        t.requested.set((cols, rows));
        self.send(ClientMsg::Resize { pane: t.id, cols, rows });
    }

    pub fn input(&self, pane: PaneId, data: Vec<u8>) {
        if !data.is_empty() {
            self.send(ClientMsg::Input { pane, data });
        }
    }

    pub fn add_listener(&self, cb: Callback<JsonValue>) -> u64 {
        let id = self.next_listener.get();
        self.next_listener.set(id + 1);
        self.listeners.borrow_mut().push((id, cb));
        id
    }

    pub fn remove_listener(&self, id: u64) {
        self.listeners.borrow_mut().retain(|(i, _)| *i != id);
    }

    fn emit(&self, event: JsonValue) {
        for (_, cb) in self.listeners.borrow().iter() {
            cb.post(event.clone());
        }
    }

    fn mark_dirty(self: &Rc<Self>, pane: PaneId) {
        self.dirty.borrow_mut().insert(pane);
        if self.frame_pending.replace(true) {
            return;
        }
        let me = self.clone();
        self.owner.run(|| {
            spawn(async move {
                next_frame().await;
                me.frame_pending.set(false);
                let dirty: Vec<PaneId> = me.dirty.borrow_mut().drain().collect();
                let terms: Vec<Rc<PaneTerm>> = {
                    let all = me.terms.borrow();
                    dirty.iter().filter_map(|id| all.get(id).cloned()).collect()
                };
                for t in terms {
                    me.owner.run(|| t.refresh());
                }
            });
        });
    }

    /// Changes the server for this workspace and drops subscriptions and
    /// requests that belonged to the previous server.
    pub async fn select_server(self: &Rc<Self>, address: Option<String>) {
        if *self.target.borrow() != address {
            self.attempt.set(self.attempt.get().wrapping_add(1));
            *self.target.borrow_mut() = address;
            self.close_connection();
            self.clear_model();
            self.status.set(Status { state: "idle".into(), generation: self.generation.get(), ..Status::default() });
        }
        self.connect().await;
    }

    pub async fn connect(self: &Rc<Self>) {
        if self.connected() || self.status.with_untracked(|s| s.state == "connecting") {
            return;
        }
        let attempt = self.attempt.get().wrapping_add(1);
        self.attempt.set(attempt);
        let target = self.target.borrow().clone();
        self.status.update(|s| {
            s.state = "connecting".into();
            s.message = None;
            s.address = target.clone();
            if target.is_some() {
                s.origin = Some("remote".into());
            }
        });
        let (tx, mut rx) = mpsc::unbounded::<ClientEvent>();
        let result = blocking(move || -> Result<ServerConnection, String> {
            let sink = move |ev| { let _ = tx.unbounded_send(ev); };
            if let Some(address) = target {
                return crate::rex::Connection::connect(address, sink).map(ServerConnection::Remote);
            }
            let (ep, origin) = client::ensure_local_server().map_err(|e| e.to_string())?;
            let conn = Connection::connect(&ep.address, &ep.token, "Nex", sink).map_err(|e| e.to_string())?;
            Ok(ServerConnection::Local(conn, origin))
        })
        .await;
        if self.attempt.get() != attempt {
            return;
        }
        let conn = match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(c) => c,
            Err(e) => {
                self.status.update(|s| {
                    s.state = "disconnected".into();
                    s.message = Some(e);
                });
                self.schedule_reconnect(attempt);
                return;
            }
        };
        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        let status = Status {
            state: "connected".into(),
            message: None,
            origin: Some(conn.origin().into()),
            address: Some(conn.info().address.clone()),
            client_id: Some(conn.client_id()),
            server: Some(conn.info().clone()),
            generation,
        };
        *self.conn.borrow_mut() = Some(conn);
        self.status.set(status);
        let terms: Vec<Rc<PaneTerm>> = self.terms.borrow().values().cloned().collect();
        for t in &terms {
            t.attached.set(false);
            t.requested.set((0, 0));
            self.attach(t);
        }
        let me = self.clone();
        self.owner.run(|| {
            spawn(async move {
                while let Some(ev) = rx.next().await {
                    if me.attempt.get() != attempt || !me.handle(ev, attempt) {
                        return;
                    }
                    while let Ok(Some(ev)) = rx.try_recv().map(Some) {
                        if me.attempt.get() != attempt || !me.handle(ev, attempt) {
                            return;
                        }
                    }
                }
            });
        });
    }

    fn schedule_reconnect(self: &Rc<Self>, attempt: u32) {
        let me = self.clone();
        self.owner.run(|| {
            spawn(async move {
                timer(std::time::Duration::from_secs(2)).await;
                if me.attempt.get() == attempt {
                    me.connect().await;
                }
            });
        });
    }

    fn clear_model(&self) {
        self.terms.borrow_mut().clear();
        self.dirty.borrow_mut().clear();
        *self.raw.borrow_mut() = Model::default();
        self.model.set(JsonValue::Null);
    }

    fn close_connection(&self) {
        self.conn.borrow_mut().take();
        for (_, tx) in self.replies.borrow_mut().drain() {
            let _ = tx.send(Reply::Error("The connection to the server closed.".into()));
        }
        for t in self.terms.borrow().values() {
            t.attached.set(false);
        }
    }

    fn handle(self: &Rc<Self>, ev: ClientEvent, attempt: u32) -> bool {
        match ev {
            ClientEvent::Message(msg) => self.handle_msg(msg),
            ClientEvent::Closed(reason) => {
                self.close_connection();
                if self.target.borrow().is_some() {
                    self.clear_model();
                }
                self.status.update(|s| {
                    s.state = "disconnected".into();
                    s.message = reason.or_else(|| Some("The server closed the connection.".into()));
                });
                self.schedule_reconnect(attempt);
                return false;
            }
        }
        true
    }

    fn handle_msg(self: &Rc<Self>, msg: ServerMsg) {
        crate::stats::incoming(&msg);
        match msg {
            ServerMsg::Model(model) => {
                // Forget terminals the server no longer has.
                let live: HashSet<PaneId> = model.panes.iter().map(|p| p.id).collect();
                self.terms.borrow_mut().retain(|id, _| live.contains(id));
                let json = serde_json::to_value(&model).unwrap_or(JsonValue::Null);
                *self.raw.borrow_mut() = model;
                self.model.set(json);
            }
            ServerMsg::Reply { id, reply } => {
                if let Some(tx) = self.replies.borrow_mut().remove(&id) {
                    let _ = tx.send(reply);
                }
            }
            ServerMsg::Snapshot { pane, cols, rows, data } => {
                let Some(t) = self.terms.borrow().get(&pane).cloned() else { return };
                {
                    // libghostty rebuilds the whole terminal from it.
                    let palette = t.emu.borrow().palette().clone();
                    let mut fresh = Emulator::from_snapshot(&data, SCROLLBACK).unwrap_or_else(|e| {
                        log::warn!("pane {pane}: {e}");
                        Emulator::new(cols, rows, SCROLLBACK)
                    });
                    fresh.set_palette(palette);
                    *t.emu.borrow_mut() = fresh;
                    *t.renderer.borrow_mut() = Renderer::new();
                    t.full.set(true);
                }
                self.drain_events(&t);
                if !t.ready.get_untracked() {
                    t.ready.set(true);
                }
                self.mark_dirty(pane);
            }
            ServerMsg::Output { pane, data } => {
                let Some(t) = self.terms.borrow().get(&pane).cloned() else { return };
                t.emu.borrow_mut().feed(&data);
                self.drain_events(&t);
                self.mark_dirty(pane);
            }
            ServerMsg::Resized { pane, cols, rows } => {
                let Some(t) = self.terms.borrow().get(&pane).cloned() else { return };
                t.emu.borrow_mut().resize(cols, rows);
                self.mark_dirty(pane);
            }
            ServerMsg::Event { pane, event } => {
                let json = match event {
                    PaneEvent::Bell => serde_json::json!({ "type": "bell", "pane": pane }),
                    PaneEvent::Notify { title, body } => {
                        serde_json::json!({ "type": "notify", "pane": pane, "title": title, "body": body })
                    }
                    PaneEvent::Activity { activity, message } => serde_json::json!({
                        "type": "activity", "pane": pane, "activity": activity.word(), "message": message
                    }),
                    PaneEvent::Clipboard { text } => {
                        serde_json::json!({ "type": "clipboard", "pane": pane, "text": text })
                    }
                    PaneEvent::Exited { code } => serde_json::json!({ "type": "exited", "pane": pane, "code": code }),
                    PaneEvent::CommandFinished { code, millis } => serde_json::json!({
                        "type": "commandFinished", "pane": pane, "code": code, "millis": millis
                    }),
                };
                self.emit(json);
            }
            ServerMsg::Welcome { .. } | ServerMsg::Rejected { .. } | ServerMsg::Pong { .. } => {}
        }
    }

    /// The client emulator's own events: replies are the server's job (its
    /// emulator answers the program), so they are dropped here; titles are
    /// kept for the view.
    fn drain_events(&self, t: &PaneTerm) {
        for ev in t.emu.borrow_mut().take_events() {
            if let EmuEvent::Title(title) = ev {
                *t.title.borrow_mut() = title;
            }
        }
    }
}

/// Runs `f` with the store when it exists (synchronous calls from TSX run
/// outside the reactive runtime, where it cannot be made).
pub fn store_if_ready(f: impl FnOnce(&Rc<Store>)) {
    if let Some(s) = STORE.with_borrow(|s| s.clone()) {
        f(&s);
    }
}

impl PaneTerm {
    /// Reads what changed since the last frame and updates the rows that
    /// did, the cursor and the scroll position (in the store's owner).
    pub fn refresh(&self) {
        let full = self.full.replace(false);
        let theme = self.theme.borrow().clone();
        let highlights = self.highlights.borrow().clone();
        let (frame, scroll) = {
            let emu = self.emu.borrow();
            let frame = self.renderer.borrow_mut().frame(emu.terminal(), &theme, &highlights, full);
            (frame, (emu.display_offset(), emu.history(), emu.rows() as usize))
        };
        batch(|| self.show(frame.rows as usize, frame.changed));
        if self.cols.get_untracked() != frame.cols {
            self.cols.set(frame.cols);
        }
        if self.cursor.get_untracked() != frame.cursor {
            self.cursor.set(frame.cursor);
        }
        let under = self.row(self.cursor.with_untracked(|c| c.y as usize));
        if !Rc::ptr_eq(&under, &self.cursor_row.get_untracked()) {
            self.cursor_row.set(under);
        }
        if self.scroll.get_untracked() != scroll {
            self.scroll.set(scroll);
        }
        self.rev.update(|r| *r += 1);
    }

    /// Shows a screen of `count` rows, `changed` of them new: rows that
    /// only moved keep their canvas, so only new ones are drawn.
    fn show(&self, count: usize, changed: Vec<(u16, RowPaint)>) {
        if changed.is_empty() && self.rows.borrow().len() == count {
            return;
        }
        let (old, slots): (Vec<Drawn>, Vec<RowSlot>) = self.rows.take().into_iter().unzip();
        let blank = Drawn::new(Rc::default());
        let mut new: Vec<Drawn> = (0..count).map(|y| old.get(y).unwrap_or(&blank).clone()).collect();
        for (y, paint) in changed {
            if let Some(row) = new.get_mut(y as usize) {
                let drawn = Drawn::new(Rc::new(paint));
                if !row.same(&drawn) {
                    *row = drawn;
                }
            }
        }
        let placed = place(&old, &new);
        let mut top = self.top.get_untracked() + placed.shift as i32;
        if top.abs() > STRIP {
            top = 0;
        }
        let rows: Vec<(Drawn, RowSlot)> = new
            .into_iter()
            .zip(placed.from)
            .enumerate()
            .map(|(y, (mut row, from))| {
                let at = top + y as i32;
                let slot = match from {
                    Some(i) => slots[i],
                    None => self
                        .spare
                        .borrow_mut()
                        .pop()
                        .unwrap_or_else(|| self.owner.run(|| RowSlot::new(row.paint.clone(), at))),
                };
                match from.map(|i| &old[i]) {
                    Some(was) if was.same(&row) => row = was.clone(),
                    _ => slot.paint.set(row.paint.clone()),
                }
                if slot.at.get_untracked() != at {
                    slot.at.set(at);
                }
                (row, slot)
            })
            .collect();
        if slots.len() != rows.len() {
            let mut all: Vec<RowSlot> = rows.iter().map(|(_, s)| *s).collect();
            all.sort_unstable_by_key(|s| s.id);
            self.spare.borrow_mut().extend(slots.iter().filter(|s| !all.contains(s)));
            self.slots.set(all);
        }
        *self.rows.borrow_mut() = rows;
        if self.top.get_untracked() != top {
            self.top.set(top);
        }
    }

    /// What screen row `y` shows.
    pub fn row(&self, y: usize) -> Rc<RowPaint> {
        self.rows.borrow().get(y).map(|(d, _)| d.paint.clone()).unwrap_or_default()
    }

    /// Draw with `theme` from the next frame on.
    pub fn set_theme(&self, theme: Rc<Theme>) {
        if **self.theme.borrow() == *theme {
            return;
        }
        self.emu.borrow_mut().set_palette(theme.palette.clone());
        *self.theme.borrow_mut() = theme;
        self.full.set(true);
    }
}

/// Redraws `pane` on the next frame (a view changed its scroll, selection or
/// highlights).
pub fn invalidate(pane: PaneId, full: bool) {
    store_if_ready(|s| {
        if full && let Some(t) = s.terms.borrow().get(&pane) {
            t.full.set(true);
        }
        s.mark_dirty(pane);
    });
}
