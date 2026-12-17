// The shell new panes start, on Windows (Settings ▸ Terminal ▸ Shell, the
// palette's Choose Default Shell…): "auto" for PowerShell, or one of the
// shells installed here (PowerShell 7, Windows PowerShell, Nushell, Command
// Prompt, then each WSL distribution, the default one first, as Windows
// Terminal lists them), or one added by hand in Settings ▸ Terminal (a name
// and a command line). A tab can also start another one (New Tab with
// Shell…, the toolbar's ⌄ beside +). macOS and Linux always start the login
// shell. The server keeps the choice, so the first pane of the next launch
// starts it too.

import { computed, effect, platform } from "nsh";
import { Nex } from "nex-native";
import * as A from "../nex/actions";
import { status } from "../nex/client";
import { setSetting, settings, type CustomShell } from "./settings";

export interface ShellChoice {
  id: string;
  name: string;
  command: string[];
}

/** Whether shells can be chosen here: Windows only. */
export const shellsChoosable = platform.os === "windows";

let found: ShellChoice[] | null = null;

/** The shells found on this machine, read once: the registry and PATH are
 * not read again for every settings change. */
function foundShells(): ShellChoice[] {
  if (found) return found;
  try {
    found = JSON.parse(Nex.shells()) as ShellChoice[];
  } catch {
    found = [];
  }
  return found;
}

/** A typed command line's arguments (double quotes group, as on Windows). */
export function splitCommand(line: string): string[] {
  try {
    return JSON.parse(Nex.splitCommand(line)) as string[];
  } catch {
    return [];
  }
}

/** A custom shell as a choice; null while its command is blank. */
function customChoice(c: CustomShell): ShellChoice | null {
  const command = splitCommand(c.command);
  if (command.length === 0) return null;
  const program = command[0].split(/[\\/]/).pop()!.replace(/\.exe$/i, "");
  return { id: c.id, name: c.name.trim() || program, command };
}

/** The shells to choose from: those found here, then those added by hand
 * (none off Windows). */
export const shellChoices = computed<ShellChoice[]>(() => {
  if (!shellsChoosable) return [];
  const custom = settings().customShells.map(customChoice).filter((c): c is ShellChoice => c !== null);
  return [...foundShells(), ...custom];
});

/** Adds a blank custom shell, to be named and given a command. */
export function addCustomShell() {
  const id = `custom:${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  setSetting("customShells", [...settings().customShells, { id, name: "", command: "" }]);
}

/** Changes a custom shell's name or command. */
export function updateCustomShell(id: string, patch: Partial<Pick<CustomShell, "name" | "command">>) {
  setSetting("customShells", settings().customShells.map((c) => (c.id === id ? { ...c, ...patch } : c)));
}

/** Removes a custom shell; new panes go back to Automatic if it was theirs. */
export function removeCustomShell(id: string) {
  setSetting("customShells", settings().customShells.filter((c) => c.id !== id));
  if (settings().shell === id) setSetting("shell", "auto");
}

/** The command the setting names; `null` for the default (also when the
 * chosen shell is no longer installed). */
export function shellCommand(id: string): string[] | null {
  if (!shellsChoosable || id === "auto") return null;
  return shellChoices().find((s) => s.id === id)?.command ?? null;
}

/** Tells the server the chosen shell whenever it or the connection changes. */
export function startShellSync() {
  effect(() => {
    const s = status();
    if (s.state !== "connected" || s.origin === "remote") return;
    void s.generation;
    void A.setShell(shellCommand(settings().shell));
  });
}

/** The default shell's name, as menus show it ("PowerShell"). */
export function defaultShellName(): string {
  const id = settings().shell;
  if (id !== "auto") {
    const c = shellChoices().find((x) => x.id === id);
    if (c) return c.name;
  }
  return shellChoices()[0]?.name ?? "PowerShell";
}

/** Opens a tab in the current session running shell `id`. */
export function newTabWithShell(id: string) {
  const c = shellChoices().find((x) => x.id === id);
  if (c) void A.newTab({ command: c.command });
}
