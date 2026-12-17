// The Session Switcher (⌘K, or the session pill): anchored under the
// pill, 195 pt wide. Typing filters the sessions; a name that matches none
// is offered as a new session. ⌘1–⌘9 pick a session, Enter the selected
// one; the current session carries a check.

import { cleanup, computed, keymap, platform, signal, View } from "nsh";
import * as A from "../nex/actions";
import { currentSessionId, remoteHost, selectHost, sessions } from "../nex/client";
import { settings } from "../state/settings";
import { bindingsOf, commandsById } from "../state/commands";
import { fuzzyFilter } from "../state/fuzzy";
import { closeOverlay } from "../state/ui";
import { PanelFrame, PanelRow, PanelSearch, PanelSeparator, shortcutLabel, size } from "../ui";

export function SessionSwitcher() {
  const query = signal("");
  // Start on the current session, as Rex does.
  let running = false;
  const runSelected = () => {
    if (running) return;
    running = true;
    queueMicrotask(() => (running = false));
    items()[selected()]?.run();
  };
  const selected = signal(Math.max(0, sessions().findIndex((s) => s.id === currentSessionId())));
  const mac = platform.os === "macos";

  type Item = { key: string; label: string; matches?: number[]; check?: boolean; shortcut?: string | null; icon?: "stackPlus" | "globe" | "monitor"; run: () => void; sep?: "before" | "inset" };

  const items = computed<Item[]>(() => {
    const q = query().trim();
    const list = fuzzyFilter(q, sessions(), (s) => s.name);
    const out: Item[] = list.map(({ item, match }, i) => ({
      key: `s${item.id}`,
      label: item.name,
      matches: match.indices,
      check: item.id === currentSessionId(),
      shortcut: i < 9 && !q ? shortcutLabel(mac ? `cmd+${i + 1}` : `alt+${i + 1}`) : null,
      run: () => {
        currentSessionId.set(item.id);
        closeOverlay();
      },
    }));
    const hosts = fuzzyFilter(q, settings().remoteHosts, (host) => host.name);
    const onHost = remoteHost();
    if (onHost && (!q || fuzzyFilter(q, ["Local Nex"], (name) => name).length > 0)) {
      out.push({
        key: "local",
        label: "Local Nex",
        icon: "monitor",
        sep: "before",
        run: () => {
          closeOverlay();
          void selectHost(null);
        },
      });
    }
    hosts.forEach(({ item, match }, i) => out.push({
      key: `host-${item.id}`,
      label: item.name,
      matches: match.indices,
      check: item.id === onHost?.id,
      icon: "globe",
      sep: i === 0 && out.at(-1)?.key !== "local" ? "before" : undefined,
      run: () => {
        closeOverlay();
        void selectHost(item);
      },
    }));
    const exact = sessions().some((s) => s.name.toLowerCase() === q.toLowerCase());
    out.push({
      key: "new",
      label: q && !exact ? `New Session “${q}”` : "New Session",
      icon: "stackPlus",
      shortcut: shortcutLabel(bindingsOf(commandsById.get("session.new")!)[0]),
      sep: "before",
      run: () => {
        closeOverlay();
        A.newSession(q && !exact ? q : undefined);
      },
    });
    return out;
  });

  const move = (d: number) => {
    const n = items().length;
    selected.set((selected() + d + n) % n);
  };
  const bindings: Record<string, () => void> = {
    up: () => move(-1),
    down: () => move(1),
    escape: closeOverlay,
    enter: runSelected,
  };
  for (let i = 1; i <= 9; i++) {
    bindings[mac ? `cmd+${i}` : `alt+${i}`] = () => {
      const s = sessions()[i - 1];
      if (s) {
        currentSessionId.set(s.id);
        closeOverlay();
      }
    };
  }
  cleanup(keymap.bind(bindings, { when: "always", repeat: true, overFocused: true }));

  return (
    <View class="absolute inset-0" onPress={closeOverlay}>
      <View class="absolute" style={{ left: platform.os === "macos" ? 79 : 3, top: 42 }}>
        <PanelFrame width={size.switcherWidth} testID="session-switcher">
          <View onPress={() => {}}>
            <PanelSearch
              testID="switcher-input"
              placeholder="Filter or create…"
              value={query()}
              onChange={(v) => {
                query.set(v);
                selected.set(0);
              }}
              onSubmit={runSelected}
            />
            <View class="mt-1.5">
              <Each of={items()} key={(it) => it.key}>
                {(it, i) => (
                  <View>
                    {it().sep === "before" ? <PanelSeparator /> : it().sep === "inset" ? <PanelSeparator inset /> : null}
                    <PanelRow
                      testID={`switcher-${it().key}`}
                      label={it().label}
                      matches={it().matches}
                      check={it().check}
                      checkColumn
                      icon={it().icon}
                      bold={!it().icon}
                      shortcut={it().shortcut}
                      selected={i() === selected()}
                      onPress={() => it().run()}
                    />
                  </View>
                )}
              </Each>
            </View>
          </View>
        </PanelFrame>
      </View>
    </View>
  );
}
