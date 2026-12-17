//! Translate Rex's string IDs and tiled layouts into the workspace model.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use nex_core::proto::*;
use serde_json::Value;

static NEXT_ID: AtomicU64 = AtomicU64::new(1 << 40);
const TERMINAL_CREATOR: &str = "com.superlogical.terminal";

#[derive(Default)]
pub(super) struct Ids {
    by_name: HashMap<String, u64>,
    by_id: HashMap<u64, String>,
}

impl Ids {
    pub fn get(&mut self, name: &str) -> u64 {
        *self.by_name.entry(name.to_owned()).or_insert_with(|| {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            self.by_id.insert(id, name.to_owned());
            id
        })
    }

    pub fn name(&self, id: u64) -> super::wire::Result<&str> {
        self.by_id
            .get(&id)
            .map(String::as_str)
            .ok_or_else(|| "The Rex session, tab or pane is no longer available.".into())
    }

    pub fn find(&self, name: &str) -> Option<u64> {
        self.by_name.get(name).copied()
    }
}

pub(super) fn items(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

pub(super) fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

pub(super) fn sessions(value: &Value) -> Vec<(String, String)> {
    items(value)
        .filter_map(|row| {
            Some((
                text(&row["session_id"])?,
                text(&row["label"]).unwrap_or_else(|| "Session".into()),
            ))
        })
        .collect()
}

pub(super) fn translate(
    ids: &mut Ids,
    order: &[(String, String)],
    views: &HashMap<String, Value>,
    metadata: &mut HashMap<PaneId, PaneInfo>,
    model: &Model,
    activity: &HashMap<SessionId, u64>,
) -> Model {
    let mut panes = Vec::new();
    let mut sessions = Vec::new();
    for (key, label) in order {
        let id = ids.get(key);
        let view = views.get(key).unwrap_or(&Value::Null);
        let mut tabs = Vec::new();
        for window in items(&view["windows"]) {
            let Some(name) = window["window_id"].as_str() else {
                continue;
            };
            let Some(layer) = items(&window["layers"]).find(|l| l["kind"] == "tiled") else {
                continue;
            };
            let mut terminals = HashMap::new();
            for block in items(&layer["blocks"]).filter(|b| b["creator_name"] == TERMINAL_CREATOR) {
                let Some(key) = block["block_id"].as_str() else {
                    continue;
                };
                let id = ids.get(key);
                terminals.insert(key, id);
                let pane = metadata.entry(id).or_insert_with(|| PaneInfo {
                    id,
                    name: None,
                    title: String::new(),
                    cwd: String::new(),
                    program: String::new(),
                    pid: None,
                    cols: 80,
                    rows: 24,
                    exited: None,
                    activity: Activity::Idle,
                    activity_message: None,
                    progress: None,
                    bell: false,
                    owner: None,
                    last_output_ms: 0,
                    at_prompt: false,
                });
                pane.name = text(&block["label"]);
            }

            let Some(layout) = layout(&layer["layout"], &terminals) else {
                continue;
            };
            let ids_in_layout = layout.panes();
            let focused = window["focused_block_id"]
                .as_str()
                .and_then(|key| terminals.get(key).copied())
                .unwrap_or(ids_in_layout[0]);
            let zoomed = window["tiled_zoomed_block_id"]
                .as_str()
                .or_else(|| window["zoomed_block_id"].as_str())
                .and_then(|key| terminals.get(key).copied());
            let id = ids.get(name);
            let muted = model.tab(id).is_some_and(|(_, tab)| tab.muted);
            tabs.push(TabInfo {
                id,
                name: text(&window["label"]),
                layout,
                focused,
                zoomed,
                muted,
            });
            panes.extend(ids_in_layout.into_iter().filter_map(|id| metadata.get(&id).cloned()));
        }
        let active_tab = view["active_window_id"]
            .as_str()
            .and_then(|key| ids.find(key))
            .filter(|id| tabs.iter().any(|t| t.id == *id))
            .or_else(|| tabs.first().map(|tab| tab.id))
            .unwrap_or_default();
        sessions.push(SessionInfo {
            id,
            name: text(&view["label"]).unwrap_or_else(|| label.clone()),
            tabs,
            active_tab,
            created_at: 0,
            last_active_at: activity.get(&id).copied().unwrap_or_default(),
        });
    }
    metadata.retain(|id, _| panes.iter().any(|pane| pane.id == *id));
    Model {
        version: model.version,
        sessions,
        panes,
    }
}

fn layout(node: &Value, terminals: &HashMap<&str, PaneId>) -> Option<Layout> {
    if let Some(key) = node["block_id"].as_str() {
        return terminals.get(key).copied().map(Layout::Pane);
    }
    let split = node.get("split")?;
    let before = layout(&split["before"], terminals);
    let after = layout(&split["after"], terminals);
    match (before, after) {
        (Some(before), Some(after)) => {
            let ratio = split["ratio"].as_f64().unwrap_or(0.5).clamp(0.01, 0.99) as f32;
            let axis = if split["direction"] == "vertical" {
                Axis::Vertical
            } else {
                Axis::Horizontal
            };
            Some(Layout::Split {
                axis,
                children: vec![(ratio, before), (1.0 - ratio, after)],
            })
        }
        (before, after) => before.or(after),
    }
}
