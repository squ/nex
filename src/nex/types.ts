// The server's model as the native module hands it over (serde's JSON of
// `nex_core::proto`): sessions own tabs, a tab owns a split layout of
// panes. The server owns all of it; the app only draws it and asks for
// changes.

export type Axis = "Horizontal" | "Vertical";

export type Layout = { Pane: number } | { Split: { axis: Axis; children: [number, Layout][] } };

export type Activity = "Idle" | "Working" | "Blocked" | "Error" | "Done";

export interface PaneInfo {
  id: number;
  name: string | null;
  title: string;
  cwd: string;
  program: string;
  pid: number | null;
  cols: number;
  rows: number;
  exited: number | null;
  activity: Activity;
  activity_message: string | null;
  progress: number | null;
  bell: boolean;
  owner: number | null;
  last_output_ms: number;
  at_prompt: boolean;
}

export interface TabInfo {
  id: number;
  name: string | null;
  layout: Layout;
  focused: number;
  zoomed: number | null;
  muted: boolean;
}

export interface SessionInfo {
  id: number;
  name: string;
  tabs: TabInfo[];
  active_tab: number;
  created_at: number;
  last_active_at: number;
}

export interface Model {
  version: number;
  sessions: SessionInfo[];
  panes: PaneInfo[];
}

export interface ServerInfo {
  version: string;
  protocol: number;
  pid: number;
  host_name: string;
  os: string;
  started_at: number;
  address: string;
  default_shell: string;
  clients: number;
}

export interface Status {
  state: "idle" | "connecting" | "connected" | "disconnected";
  message: string | null;
  origin: "running" | "spawned" | "embedded" | "remote" | null;
  address: string | null;
  clientId: number | null;
  server: ServerInfo | null;
  generation: number;
}

export type SplitDirection = "Right" | "Left" | "Down" | "Up" | "Auto";
export type Direction = "Left" | "Right" | "Up" | "Down";

export interface DirEntry {
  name: string;
  is_dir: boolean;
  size: number;
}

export interface DirListing {
  path: string;
  entries: DirEntry[];
}

export type PaneEvent =
  | { type: "bell"; pane: number }
  | { type: "notify"; pane: number; title: string | null; body: string }
  | { type: "activity"; pane: number; activity: string; message: string | null }
  | { type: "clipboard"; pane: number; text: string }
  | { type: "exited"; pane: number; code: number }
  | { type: "commandFinished"; pane: number; code: number | null; millis: number };

export function layoutPanes(layout: Layout): number[] {
  if ("Pane" in layout) return [layout.Pane];
  return layout.Split.children.flatMap(([, child]) => layoutPanes(child));
}

export const emptyModel: Model = { version: 0, sessions: [], panes: [] };
