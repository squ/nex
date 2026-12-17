// Settings ▸ Remote Hosts: servers are added, configured and revoked, and
// the list persists in settings.
//
//   NEX_HOME=<temp dir> NEX_NO_DAEMON=1 nsh test tests/remote-hosts.test.tsx

import { expect, open, test } from "nsh/test";
import { remoteHostProblem, validRemoteHostUrl, type RemoteHost } from "../src/state/remoteHosts";

const HOST: RemoteHost = { id: "host-1", name: "Studio", url: "https://studio.tailnet.ts.net", icon: "globe" };

async function openHosts(remoteHosts: unknown[] = []) {
  const app = await open("../App.tsx", {
    platform: "macos",
    width: 1200,
    height: 720,
    storage: { "nex.settings.v1": JSON.stringify({ onboarded: true, revision: 7, remoteHosts }) },
  });
  await app.waitFor("id:toolbar-palette", { timeout: 20000 });
  await app.keyboard.press("cmd+,");
  await app.waitFor("id:settings-nav-remote-hosts", { timeout: 10000 });
  await app.press("id:settings-nav-remote-hosts");
  await app.waitFor("id:page-remote-hosts");
  return app;
}

function savedHosts(app: Awaited<ReturnType<typeof openHosts>>): any[] {
  return JSON.parse(app.storage()["nex.settings.v1"] ?? "{}").remoteHosts ?? [];
}

/** Replaces an input's text: the field selects all on focus, so typing replaces. */
async function replaceText(app: Awaited<ReturnType<typeof openHosts>>, id: string, text: string) {
  await app.type(id, text);
}

test("host validation accepts HTTP addresses and rejects duplicates", () => {
  expect(validRemoteHostUrl("https://studio.tailnet.ts.net")).toBe(true);
  expect(validRemoteHostUrl("http://127.0.0.1:7297")).toBe(true);
  expect(validRemoteHostUrl("rex://工作 Mac")).toBe(true);
  expect(validRemoteHostUrl("rex://Studio-1")).toBe(true);
  expect(validRemoteHostUrl("rex://pair?t=secret")).toBe(false);
  expect(validRemoteHostUrl("rex://pair")).toBe(false);
  expect(validRemoteHostUrl("rex://-S")).toBe(false);
  expect(validRemoteHostUrl("ftp://studio")).toBe(false);
  expect(validRemoteHostUrl("https://bad host")).toBe(false);
  expect(validRemoteHostUrl("")).toBe(false);
  const existing = [HOST];
  expect(remoteHostProblem({ url: "ftp://studio", name: "Build", icon: "globe" }, existing)).toBe("url");
  expect(remoteHostProblem({ url: "https://build.example", name: "  ", icon: "globe" }, existing)).toBe("name");
  expect(remoteHostProblem({ url: "https://build.example", name: "studio", icon: "globe" }, existing)).toBe("duplicate");
  expect(remoteHostProblem({ url: "https://build.example", name: "studio", icon: "globe" }, existing, HOST.id)).toBe(null);
});

test("a server is added after validation and persisted", async () => {
  const app = await openHosts();
  expect(app.count("id:remote-hosts-empty")).toBe(1);
  await app.press("id:remote-host-add");
  await app.waitFor("id:remote-host-dialog");

  // Empty fields, a missing name and a non-HTTP address are rejected without saving.
  await app.press("id:remote-host-save");
  await app.waitFor("id:remote-host-error");
  await app.waitFor("text:Enter an HTTP(S) address or rex://host-label.");
  expect(savedHosts(app)).toEqual([]);

  await app.type("id:remote-host-url", "https://studio.tailnet.ts.net");
  await app.press("id:remote-host-save");
  await app.waitFor("text:Enter a name.");
  expect(savedHosts(app)).toEqual([]);

  await app.type("id:remote-host-name", "Studio");
  await replaceText(app, "id:remote-host-url", "ftp://studio");
  await app.press("id:remote-host-save");
  await app.waitFor("text:Enter an HTTP(S) address or rex://host-label.");
  expect(savedHosts(app)).toEqual([]);

  await replaceText(app, "id:remote-host-url", "https://studio.tailnet.ts.net");
  await app.press("id:remote-host-save");
  await app.waitFor("id:remote-host-dialog", { state: "gone" });
  await app.waitFor("id:remote-host-row-0");
  expect(app.count("id:remote-hosts-empty")).toBe(0);
  await app.waitUntil(() => savedHosts(app).length === 1, { timeout: 5000 });
  const [saved] = savedHosts(app);
  expect(saved.name).toBe("Studio");
  expect(saved.url).toBe("https://studio.tailnet.ts.net");
  expect(saved.icon).toBe("globe");

  // A second server cannot reuse the first name, ignoring case.
  await app.press("id:remote-host-add");
  await app.waitFor("id:remote-host-dialog");
  await app.type("id:remote-host-url", "https://build.tailnet.ts.net");
  await app.type("id:remote-host-name", "studio");
  await app.press("id:remote-host-save");
  await app.waitFor("text:A server with this name already exists.");
  expect(savedHosts(app).length).toBe(1);
});

test("a server is configured, cancelled, and revoked", async () => {
  const app = await openHosts([HOST]);
  await app.waitFor("id:remote-host-row-0");
  await app.press("id:remote-host-configure-0");
  await app.waitFor("id:remote-host-dialog");
  expect(app.value("id:remote-host-url")).toBe(HOST.url);
  expect(app.value("id:remote-host-name")).toBe(HOST.name);

  // Cancel keeps the saved values.
  await replaceText(app, "id:remote-host-name", "Ignored");
  await app.press("id:remote-host-cancel");
  await app.waitFor("id:remote-host-dialog", { state: "gone" });
  await app.waitFor("text:Studio", { timeout: 5000 });
  expect(savedHosts(app)[0].name).toBe("Studio");

  // Configure saves the new name, address and icon on the same entry.
  await app.press("id:remote-host-configure-0");
  await app.waitFor("id:remote-host-dialog");
  await replaceText(app, "id:remote-host-name", "Build");
  await replaceText(app, "id:remote-host-url", "https://build.tailnet.ts.net");
  await app.press("id:remote-host-icon");
  await app.press("label:Server");
  await app.press("id:remote-host-save");
  await app.waitFor("id:remote-host-dialog", { state: "gone" });
  await app.waitFor("text:Build");
  await app.waitUntil(() => savedHosts(app)[0]?.name === "Build", { timeout: 5000 });
  expect(savedHosts(app)).toEqual([{ id: HOST.id, name: "Build", url: "https://build.tailnet.ts.net", icon: "server" }]);

  // Revoke asks first; Cancel keeps the host, Revoke removes it and shows a toast.
  await app.press("id:remote-host-revoke-0");
  await app.waitFor("id:remote-host-revoke-dialog");
  await app.press("id:remote-host-revoke-cancel");
  await app.waitFor("id:remote-host-revoke-dialog", { state: "gone" });
  expect(app.count("id:remote-host-row-0")).toBe(1);

  await app.press("id:remote-host-revoke-0");
  await app.waitFor("id:remote-host-revoke-dialog");
  await app.press("id:remote-host-revoke-confirm");
  await app.waitFor("id:remote-host-revoke-dialog", { state: "gone" });
  await app.waitFor("id:remote-hosts-empty");
  await app.waitFor("text:Revoked Build");
  await app.waitUntil(() => savedHosts(app).length === 0, { timeout: 5000 });
});

test("switching away from an unreachable Rex host restores the local workspace", async () => {
  const app = await openHosts([{ ...HOST, url: "http://127.0.0.1:1" }]);
  await app.press("id:remote-host-connect-0");
  await app.waitFor("id:remote-host-disconnect-0");
  await app.waitFor("id:workspace-connection-message");
  await app.press("id:remote-host-disconnect-0");
  await app.waitFor("id:remote-host-connect-0");
  await app.waitFor("id:workspace-connection-message", { state: "gone" });
  expect(savedHosts(app)[0].id).toBe(HOST.id);
});
