use nex_core::layout;
use nex_core::proto::*;
use serde_json::{Value, json};

use super::Worker;
use super::wire::Result;

impl Worker {
    pub(super) fn request(&mut self, request: Request) -> Result<Reply> {
        match request {
            Request::ServerInfo => Ok(Reply::ServerInfo(self.info.clone())),
            Request::CreateSession { name, cwd, command } => {
                let mut args = json!({ "initial_windows": [{ "layout": shell(cwd, command) }] });
                if let Some(name) = name {
                    args["label"] = json!(name);
                }
                let result = self.control.call("session.create", args)?;
                let session = id(&result["session_id"])?;
                let window = &result["initial_windows"][0];
                self.refresh_list = true;
                self.activity.insert(self.ids.get(session), active_time());
                Ok(Reply::Session(
                    self.ids.get(session),
                    self.ids.get(id(&window["window_id"])?),
                    self.ids.get(id(&window["block_ids"][0])?),
                ))
            }
            Request::RenameSession { session, name } => {
                let args = json!({ "session_id": self.ids.name(session)?, "label": name });
                self.mutate("session.set_label", args)
            }
            Request::CloseSession { session } => {
                let args = json!({ "session_id": self.ids.name(session)? });
                self.mutate("session.destroy", args)?;
                self.refresh_list = true;
                Ok(Reply::Ok)
            }
            Request::NewTab {
                session,
                cwd,
                after,
                command,
            } => {
                let sid = self.ids.name(session)?.to_owned();
                let result = self.control.call(
                    "session.new_window",
                    json!({ "session_id": sid, "layout": shell(cwd, command) }),
                )?;
                let window = id(&result["window_id"])?;
                self.refresh.insert(sid.clone());
                if let Some(before) = self.model.session(session).and_then(|session| {
                    let index = session.tabs.iter().position(|t| Some(t.id) == after)?;
                    session.tabs.get(index + 1)
                }) {
                    let args = json!({ "session_id": sid, "window_id": window, "before_window_id": self.ids.name(before.id)? });
                    self.mutate("session.move_window", args)?;
                }
                Ok(Reply::Tab(
                    self.ids.get(window),
                    self.ids.get(id(&result["block_ids"][0])?),
                ))
            }
            Request::CloseTab { tab } => {
                let args = self.tab_args(tab)?;
                self.mutate("session.close_window", args)
            }
            Request::RenameTab { tab, name } => {
                let mut args = self.tab_args(tab)?;
                args["label"] = json!(name.unwrap_or_default());
                self.mutate("session.set_window_label", args)
            }
            Request::MoveTab { tab, index } => {
                let (session, _) = self.model.tab(tab).ok_or("The Rex tab closed.")?;
                let mut args = self.tab_args(tab)?;
                if let Some(before) = session.tabs.iter().filter(|t| t.id != tab).nth(index) {
                    args["before_window_id"] = json!(self.ids.name(before.id)?);
                }
                self.mutate("session.move_window", args)
            }
            Request::SelectTab { tab } => {
                let args = self.tab_args(tab)?;
                self.mutate("session.focus_window", args)
            }
            Request::MuteTab { tab, muted } => {
                let sessions = &mut self.model.sessions;
                let tab = sessions
                    .iter_mut()
                    .flat_map(|s| &mut s.tabs)
                    .find(|t| t.id == tab)
                    .ok_or("The Rex tab closed.")?;
                tab.muted = muted;
                self.model.version += 1;
                self.emit(ServerMsg::Model(self.model.clone()));
                Ok(Reply::Ok)
            }
            Request::Split {
                pane,
                direction,
                cwd,
                share,
            } => {
                let (axis, side) = self.split_side(pane, direction);
                let mut args = self.pane_args(pane)?;
                let obj = args.as_object_mut().unwrap();
                let anchor = obj.remove("block_id").unwrap();
                obj.insert("anchor_id".into(), anchor);
                args["direction"] = json!(axis);
                args["side"] = json!(side);
                args["layout"] = shell(cwd, None);
                if let Some(share) = share {
                    args["ratio"] = json!(if side == "before" { share } else { 1.0 - share });
                }
                let session = id(&args["session_id"])?.to_owned();
                let result = self.control.call("session.new_split", args)?;
                self.refresh.insert(session);
                Ok(Reply::Pane(self.ids.get(id(&result["block_ids"][0])?)))
            }
            Request::ClosePane { pane } => {
                let args = self.pane_args(pane)?;
                self.mutate("block.close", args)
            }
            Request::FocusPane { pane } => {
                let args = self.pane_args(pane)?;
                self.mutate("session.focus_block", args)
            }
            Request::FocusDirection { pane, direction } => {
                let (_, tab) = self.model.tab_of_pane(pane).ok_or("The Rex pane closed.")?;
                if let Some(other) = layout::neighbor_around(&tab.layout, pane, direction) {
                    let args = self.pane_args(other)?;
                    self.mutate("session.focus_block", args)?;
                }
                Ok(Reply::Ok)
            }
            Request::SetShares { tab, path, shares } => {
                let (_, info) = self.model.tab(tab).ok_or("The Rex tab closed.")?;
                let mut next = info.layout.clone();
                if !layout::set_shares(&mut next, &path, &shares) {
                    return Err("The Rex split has changed.".into());
                }
                self.resize_layout(tab, next)
            }
            Request::ResizePane {
                pane,
                direction,
                amount,
            } => {
                let (_, tab) = self.model.tab_of_pane(pane).ok_or("The Rex pane closed.")?;
                let mut next = tab.layout.clone();
                layout::resize(&mut next, pane, direction, amount);
                self.resize_layout(tab.id, next)
            }
            Request::Balance { tab } => {
                let (_, info) = self.model.tab(tab).ok_or("The Rex tab closed.")?;
                let mut next = info.layout.clone();
                layout::balance(&mut next);
                self.resize_layout(tab, next)
            }
            Request::Zoom { pane, zoom } => {
                let (_, tab) = self.model.tab_of_pane(pane).ok_or("The Rex pane closed.")?;
                let mut args = self.pane_args(pane)?;
                args["zoom"] = json!(zoom.unwrap_or(tab.zoomed != Some(pane)));
                self.mutate("session.zoom_block", args)
            }
            Request::DockPane {
                pane,
                target,
                direction,
            } => {
                let (axis, side) = self.split_side(target, direction);
                let mut args = self.pane_args(pane)?;
                args["anchor_block_id"] = json!(self.ids.name(target)?);
                args["direction"] = json!(axis);
                args["side"] = json!(side);
                self.mutate("session.move_block", args)
            }
            Request::SwapPanes { a, b } => self.swap(a, b),
            Request::SwapDirection { pane, direction } => {
                let (_, tab) = self.model.tab_of_pane(pane).ok_or("The Rex pane closed.")?;
                if let Some(other) = layout::neighbor(&tab.layout, pane, direction) {
                    self.swap(pane, other)?;
                }
                Ok(Reply::Ok)
            }
            Request::MovePaneToTab { pane, tab: Some(tab) } => {
                let (_, target) = self.model.tab(tab).ok_or("The Rex tab closed.")?;
                let mut args = self.pane_args(pane)?;
                args["anchor_block_id"] = json!(self.ids.name(target.focused)?);
                args["direction"] = json!("horizontal");
                self.mutate("session.move_block", args)
            }
            Request::RenamePane { pane, name } => {
                let mut args = self.pane_args(pane)?;
                args["label"] = json!(name.unwrap_or_default());
                self.mutate("session.set_block_label", args)
            }
            Request::ClearScrollback { pane, screen: true } => {
                let mut args = self.pane_args(pane)?;
                args["method"] = json!("clear");
                self.control.call("block.method", args)?;
                Ok(Reply::Ok)
            }
            Request::MarkSeen { .. } => Ok(Reply::Ok),
            _ => Err("This action is unavailable on a remote Rex server.".into()),
        }
    }

    fn mutate(&mut self, method: &str, args: Value) -> Result<Reply> {
        let session = id(&args["session_id"])?.to_owned();
        self.control.call(method, args)?;
        self.refresh.insert(session);
        Ok(Reply::Ok)
    }

    fn tab_args(&self, tab: TabId) -> Result<Value> {
        let (session, _) = self.model.tab(tab).ok_or("The Rex tab closed.")?;
        Ok(json!({ "session_id": self.ids.name(session.id)?, "window_id": self.ids.name(tab)? }))
    }

    fn split_side(&self, pane: PaneId, direction: SplitDirection) -> (&'static str, &'static str) {
        match direction {
            SplitDirection::Right => ("horizontal", "after"),
            SplitDirection::Left => ("horizontal", "before"),
            SplitDirection::Down => ("vertical", "after"),
            SplitDirection::Up => ("vertical", "before"),
            SplitDirection::Auto
                if self
                    .model
                    .pane(pane)
                    .is_some_and(|p| u32::from(p.cols) >= u32::from(p.rows) * 2) =>
            {
                ("horizontal", "after")
            }
            SplitDirection::Auto => ("vertical", "after"),
        }
    }

    fn resize_layout(&mut self, tab: TabId, next: Layout) -> Result<Reply> {
        let (session, info) = self.model.tab(tab).ok_or("The Rex tab closed.")?;
        let session = self.ids.name(session.id)?.to_owned();
        let mut splits = Vec::new();
        changed_splits(&info.layout, &next, &mut splits);
        for (axis, before, after, ratio) in splits {
            let args = json!({
                "session_id": session, "direction": if axis == Axis::Vertical { "vertical" } else { "horizontal" },
                "before_block_id": self.ids.name(before)?, "after_block_id": self.ids.name(after)?, "ratio": ratio,
            });
            self.mutate("session.resize_pane", args)?;
        }
        Ok(Reply::Ok)
    }

    fn swap(&mut self, pane: PaneId, other: PaneId) -> Result<Reply> {
        let mut args = self.pane_args(pane)?;
        args["other_block_id"] = json!(self.ids.name(other)?);
        self.mutate("session.swap_blocks", args)
    }
}

fn changed_splits(before: &Layout, after: &Layout, out: &mut Vec<(Axis, PaneId, PaneId, f32)>) {
    if let (Layout::Split { axis, children: old }, Layout::Split { children: new, .. }) = (before, after)
        && let ([(old_ratio, a), (_, b)], [(ratio, new_a), (_, new_b)]) = (old.as_slice(), new.as_slice())
    {
        if (old_ratio - ratio).abs() > 0.00001 {
            out.push((*axis, a.panes()[0], b.panes()[0], *ratio));
        }
        changed_splits(a, new_a, out);
        changed_splits(b, new_b, out);
    }
}

fn id(value: &Value) -> Result<&str> {
    value
        .as_str()
        .ok_or_else(|| "Rex did not return the expected resource ID.".into())
}

fn shell(cwd: Option<String>, command: Option<Vec<String>>) -> Value {
    let mut options = json!({});
    if let Some(cwd) = cwd.filter(|cwd| !cwd.is_empty()) {
        options["cwd"] = json!(cwd);
    }
    if let Some(command) = command {
        options["command"] = json!(command);
    }
    json!({ "block": { "flavor": "com.superlogical.terminal.shell", "options": options } })
}

fn active_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
