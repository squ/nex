// Remote hosts: the servers configured under Settings ▸ Remote Hosts.
// Entries live in settings (remoteHosts) so they save with the app's
// preferences. This module holds the validation and list operations the
// page uses.

import { setSetting } from "./settings";

export type RemoteHostIcon = "globe" | "server" | "cloud" | "macbook" | "macmini" | "macstudio" | "desktop";

export interface RemoteHost {
  id: string;
  name: string;
  url: string;
  icon: RemoteHostIcon;
}

export const REMOTE_HOST_ICONS: { value: RemoteHostIcon; label: string }[] = [
  { value: "globe", label: "Globe" },
  { value: "server", label: "Server" },
  { value: "cloud", label: "Cloud" },
  { value: "macbook", label: "MacBook" },
  { value: "macmini", label: "Mac mini" },
  { value: "macstudio", label: "Mac Studio" },
  { value: "desktop", label: "Desktop" },
];

export type RemoteHostDraft = Pick<RemoteHost, "name" | "url" | "icon">;
export type RemoteHostProblem = "url" | "name" | "duplicate";

const normalize = (value: string) => value.trim();

/** Accept direct WebSockets over HTTP(S) or a saved Rex CLI label. */
export function validRemoteHostUrl(value: string): boolean {
  const text = value.trim();
  if (text.startsWith("rex://")) {
    const label = text.slice(6);
    return label.toLowerCase() !== "pair" && /^[\p{L}\p{N}_][\p{L}\p{N} ._'’-]{0,63}$/u.test(label);
  }
  if (!text || /\s/.test(text)) return false;
  try {
    const url = new URL(text);
    return (url.protocol === "http:" || url.protocol === "https:") && url.hostname.length > 0 && !url.username && !url.password;
  } catch {
    return false;
  }
}

/** What is wrong with `draft`, or null when it can be saved. `hosts` are
 * the existing entries; `editingId` is the entry being changed. */
export function remoteHostProblem(draft: RemoteHostDraft, hosts: readonly RemoteHost[], editingId?: string): RemoteHostProblem | null {
  if (!validRemoteHostUrl(draft.url)) return "url";
  const name = normalize(draft.name);
  if (!name) return "name";
  const lower = name.toLowerCase();
  if (hosts.some((h) => h.id !== editingId && h.name.trim().toLowerCase() === lower)) return "duplicate";
  return null;
}

/** The message the form shows for a problem. */
export function remoteHostProblemText(problem: RemoteHostProblem): string {
  switch (problem) {
    case "url":
      return "Enter an HTTP(S) address or rex://host-label.";
    case "name":
      return "Enter a name.";
    case "duplicate":
      return "A server with this name already exists.";
  }
}

export function newRemoteHostId(hosts: readonly RemoteHost[]): string {
  for (;;) {
    const id = `host-${Date.now().toString(36)}${Math.floor(Math.random() * 1e6).toString(36)}`;
    if (!hosts.some((h) => h.id === id)) return id;
  }
}

/** Adds a host, or replaces the one with `editingId`; trims its fields. */
export function saveRemoteHost(draft: RemoteHostDraft, hosts: readonly RemoteHost[], editingId?: string): RemoteHost[] {
  const name = normalize(draft.name);
  const url = normalize(draft.url);
  const next = editingId
    ? hosts.map((h) => (h.id === editingId ? { ...h, name, url, icon: draft.icon } : h))
    : [...hosts, { id: newRemoteHostId(hosts), name, url, icon: draft.icon }];
  setSetting("remoteHosts", next);
  return next;
}

/** Removes a host (a revoke) and saves the list. */
export function revokeRemoteHost(id: string, hosts: readonly RemoteHost[]): RemoteHost[] {
  const next = hosts.filter((h) => h.id !== id);
  setSetting("remoteHosts", next);
  return next;
}
