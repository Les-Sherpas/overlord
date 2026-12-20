import { CONTRACT } from "@overlord/core/plugins/bridge";
import { type OverlordPlugin, CONTRACT as SDK_CONTRACT } from "@overlord/plugin-sdk";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { install, PluginRequestError } from "./bridgeCore";

const THEME = {
  colours: { background: "#101010", primary: "#00aaaa" },
  fonts: { mono: "Mono", sans: "Sans" },
  scheme: "dark",
  text_scale: 1.25,
} as const;
const HOST = { contract: { major: 1, minor: 0 }, overlord_version: "10.1.0" };
const INIT = {
  grants: [],
  host: HOST,
  kind: "init",
  plugin: { id: "p@m", screen: "s", version: "1.0.0", workspace: { name: "overlord" } },
  theme: THEME,
  v: 1,
};

let parent: { postMessage: ReturnType<typeof vi.fn> };
let remove: () => void;

const plugin = () => (window as unknown as { overlordPlugin: OverlordPlugin }).overlordPlugin;

function fromHost(data: unknown, source: unknown = parent): void {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: source });
  window.dispatchEvent(event);
}

beforeEach(() => {
  window.history.replaceState({}, "", "/index.html?plugin_load_token=tok-9");
  parent = { postMessage: vi.fn() };
  remove = install(window, parent as unknown as Window);
});
afterEach(() => {
  remove();
  document.documentElement.removeAttribute("style");
  document.documentElement.removeAttribute("data-overlord-scheme");
  for (const style of document.head.querySelectorAll("style")) {
    style.remove();
  }
});

describe("the plugin kit", () => {
  it("says ready once, with the token of its URL", () => {
    expect(parent.postMessage).toHaveBeenCalledExactlyOnceWith(
      { kind: "ready", token: "tok-9", v: 1 },
      "*",
    );
  });

  it("sets every colour as a custom property, the fonts, the text size and the scheme on init, and resolves ready with it", async () => {
    fromHost(INIT);
    const root = document.documentElement;
    expect(root.style.getPropertyValue("--primary")).toBe("#00aaaa");
    expect(root.style.getPropertyValue("--font-sans")).toBe("Sans");
    expect(root.style.getPropertyValue("--ui-text-scale")).toBe("1.25");
    expect(root.getAttribute("data-overlord-scheme")).toBe("dark");
    expect(root.style.colorScheme).toBe("dark");
    await expect(plugin().ready).resolves.toMatchObject({
      plugin: { workspace: { name: "overlord" } },
    });
  });

  it("recolours on a theme frame and tells the plugin's listeners, but not for init", () => {
    const heard = vi.fn();
    plugin().onTheme(heard);
    fromHost(INIT);
    expect(heard).not.toHaveBeenCalled();
    fromHost({
      kind: "theme",
      theme: { ...THEME, colours: { primary: "#ff00ff" }, scheme: "light" },
      v: 1,
    });
    expect(document.documentElement.style.getPropertyValue("--primary")).toBe("#ff00ff");
    expect(document.documentElement.getAttribute("data-overlord-scheme")).toBe("light");
    expect(document.documentElement.style.colorScheme).toBe("light");
    expect(heard).toHaveBeenCalledOnce();
  });

  it("holds the page's transitions off while it recolours, then lets them run again", () => {
    vi.useFakeTimers();
    try {
      fromHost(INIT);
      const held = () =>
        [...document.head.querySelectorAll("style")].some((s) =>
          s.textContent?.includes("transition:none"),
        );
      expect(held()).toBe(true);
      vi.runAllTimers();
      expect(held()).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops telling a listener that unsubscribed", () => {
    const heard = vi.fn();
    plugin().onTheme(heard)();
    fromHost(INIT);
    fromHost({ kind: "theme", theme: THEME, v: 1 });
    expect(heard).not.toHaveBeenCalled();
  });

  it("ignores a frame from any window but its parent, and one that is not version 1", () => {
    fromHost(INIT, {});
    fromHost({ ...INIT, v: 2 });
    fromHost("init");
    expect(document.documentElement.style.getPropertyValue("--primary")).toBe("");
  });

  it("posts an action with its token and settles when the host's result for its id arrives", async () => {
    const done = plugin().setBadge(3, "reference notes");
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toEqual({
      action: { a: "setBadge", count: 3, label: "reference notes" },
      id: sent.id,
      kind: "action",
      token: "tok-9",
      v: 1,
    });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: null });
    await expect(done).resolves.toBeUndefined();
  });

  it("resolves a call with the value of the host's result, and posts the operation and its params", async () => {
    const done = plugin().call("todos.list", { limit: 5 });
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toEqual({
      id: sent.id,
      kind: "call",
      op: "todos.list",
      params: { limit: 5 },
      token: "tok-9",
      v: 1,
    });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: { items: [], total: 0 } });
    await expect(done).resolves.toEqual({ items: [], total: 0 });
  });

  it("fetch posts net.fetch with the url and the init, and resolves with the egress answer", async () => {
    const done = plugin().fetch("https://api.example.com/now", {
      method: "POST",
      secret: { header: "Authorization", prefix: "Bearer ", ref: "op://Private/Weather/key" },
    });
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toEqual({
      id: sent.id,
      kind: "call",
      op: "net.fetch",
      params: {
        method: "POST",
        secret: { header: "Authorization", prefix: "Bearer ", ref: "op://Private/Weather/key" },
        url: "https://api.example.com/now",
      },
      token: "tok-9",
      v: 1,
    });
    const answer = { body: "{}", headers: {}, status: 200 };
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: answer });
    await expect(done).resolves.toEqual(answer);
  });

  it("sends no params as an empty object, and rejects a call with the host's typed error", async () => {
    const done = plugin().call("sessions.list");
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number; params: unknown }];
    expect(sent.params).toEqual({});
    fromHost({
      error: { code: "permission_denied", message: "sessions.list needs sessions.read" },
      id: sent.id,
      kind: "result",
      ok: false,
      v: 1,
    });
    await expect(done).rejects.toEqual(
      new PluginRequestError("permission_denied", "sessions.list needs sessions.read"),
    );
  });

  it("rejects a call with the reason and GitHub failure the host gave beside the code", async () => {
    const done = plugin().call("github.graphql", { owner: "acme", query: "{ viewer { login } }" });
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    const github = {
      granted: ["repo"],
      kind: "missing_scope",
      needed: ["read:project"],
      token: { kind: "account", name: null },
    } as const;
    const reason = { granted: ["repo"], kind: "missing_scope" } as const;
    fromHost({
      error: { code: "upstream", message: "lacks a scope", reason, github },
      id: sent.id,
      kind: "result",
      ok: false,
      v: 1,
    });
    const refused = await done.catch((error: unknown) => error);
    expect(refused).toBeInstanceOf(PluginRequestError);
    expect((refused as PluginRequestError).reason).toEqual(reason);
    expect((refused as PluginRequestError).github).toEqual(github);
  });

  it("subscribes to topics and settles with the host's answer, a refusal rejecting", async () => {
    const done = plugin().subscribe(["sessions", "plugin"]);
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toEqual({
      id: sent.id,
      kind: "subscribe",
      token: "tok-9",
      topics: ["sessions", "plugin"],
      v: 1,
    });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: null });
    await expect(done).resolves.toBeUndefined();
    const refused = plugin().subscribe(["artifacts"]);
    const [again] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    fromHost({
      error: { code: "permission_denied", message: "artifacts needs artifacts.read" },
      id: again.id,
      kind: "result",
      ok: false,
      v: 1,
    });
    await expect(refused).rejects.toBeInstanceOf(PluginRequestError);
  });

  it("tells the plugin's listeners which topics moved until they stop", () => {
    const heard = vi.fn();
    const stop = plugin().onChanged(heard);
    fromHost({ kind: "changed", topics: ["plugin"], v: 1 });
    expect(heard).toHaveBeenCalledExactlyOnceWith(["plugin"]);
    stop();
    fromHost({ kind: "changed", topics: ["plugin"], v: 1 });
    fromHost({ kind: "changed", topics: ["todos"], v: 1 }, window);
    expect(heard).toHaveBeenCalledOnce();
  });

  it("asks the host to open an artifact, and rejects with the host's refusal", async () => {
    const done = plugin().openArtifact("art-k3j9x2qd");
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toMatchObject({
      action: { a: "openArtifact", id: "art-k3j9x2qd" },
      kind: "action",
    });
    fromHost({
      error: { code: "permission_denied", message: "no artifacts.read" },
      id: sent.id,
      kind: "result",
      ok: false,
      v: 1,
    });
    await expect(done).rejects.toMatchObject({ code: "permission_denied" });
  });

  it("asks the host to open the plugin's settings, and resolves once it acknowledged", async () => {
    const done = plugin().openSettings();
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toMatchObject({ action: { a: "openSettings" }, kind: "action" });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: null });
    await expect(done).resolves.toBeUndefined();
  });

  it("cite posts the row as a cite action, and settles with the host's answer", async () => {
    const done = plugin().cite({ ref: "deploy-2", title: "Ship the API" });
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toMatchObject({
      action: { a: "cite", facts: [], ref: "deploy-2", title: "Ship the API" },
      kind: "action",
    });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: null });
    await expect(done).resolves.toBeUndefined();
  });

  it("citeButton draws a Cite button whose click cites its row, reads Cited once the host took it, and shows a refusal", async () => {
    // The kit builds a real button from this page's document; the SDK's type names only what it uses of one.
    const button = plugin().citeButton({
      facts: ["unlocks billing"],
      ref: "r1",
      title: "Row one",
    }) as unknown as HTMLButtonElement;
    expect(button.className).toBe("overlord-cite");
    expect(button.textContent).toBe("Cite");
    button.click();
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toMatchObject({
      action: { a: "cite", facts: ["unlocks billing"], ref: "r1", title: "Row one" },
    });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: null });
    await vi.waitFor(() => expect(button.textContent).toBe("Cited"));
    expect(button.getAttribute("aria-pressed")).toBe("true");

    const refused = plugin().citeButton({
      ref: "r2",
      title: "Row two",
    }) as unknown as HTMLButtonElement;
    refused.click();
    const [second] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    fromHost({
      error: { code: "permission_denied", message: "cite needs chat.cite" },
      id: second.id,
      kind: "result",
      ok: false,
      v: 1,
    });
    await vi.waitFor(() => expect(refused.getAttribute("title")).toBe("cite needs chat.cite"));
    expect(refused.textContent).toBe("Cite");
  });

  it("asks the host to open a url, and settles with its answer", async () => {
    const done = plugin().openUrl("https://github.com/x");
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    expect(sent).toMatchObject({
      action: { a: "openUrl", url: "https://github.com/x" },
      kind: "action",
    });
    fromHost({ id: sent.id, kind: "result", ok: true, v: 1, value: null });
    await expect(done).resolves.toBeUndefined();
  });

  it("resolves ready with the kinds and the permissions the host granted", async () => {
    const permissions = [{ kind: "links", origins: ["https://github.com"] }];
    fromHost({ ...INIT, grants: ["links"], permissions });
    await expect(plugin().ready).resolves.toMatchObject({ grants: ["links"], permissions });
  });

  it("rejects an action with the host's typed error", async () => {
    const done = plugin().setSubtitle("x");
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    fromHost({
      error: { code: "unsupported", message: "nope" },
      id: sent.id,
      kind: "result",
      ok: false,
      v: 1,
    });
    await expect(done).rejects.toEqual(new PluginRequestError("unsupported", "nope"));
  });

  it("hands Escape and the dock's fold shortcut to the host, and no other key", () => {
    const press = (init: KeyboardEventInit) =>
      document.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init }));
    press({ key: "a" });
    expect(parent.postMessage).toHaveBeenCalledTimes(1);
    press({ code: "Escape", key: "Escape" });
    press({ altKey: true, code: "KeyB", key: "b", metaKey: true });
    expect(parent.postMessage).toHaveBeenCalledTimes(3);
    expect(parent.postMessage).toHaveBeenLastCalledWith(
      {
        key: {
          altKey: true,
          code: "KeyB",
          ctrlKey: false,
          key: "b",
          metaKey: true,
          shiftKey: false,
        },
        kind: "key",
        token: "tok-9",
        v: 1,
      },
      "*",
    );
  });
});

describe("the plugin kit following a session", () => {
  it("asks the host to follow from a cursor, and settles with its answer", async () => {
    fromHost(INIT);
    const followed = plugin().follow("Lead", "c1");
    expect(parent.postMessage).toHaveBeenLastCalledWith(
      { after: "c1", id: 1, kind: "follow", session: "Lead", token: "tok-9", v: 1 },
      "*",
    );
    fromHost({ id: 1, kind: "result", ok: true, v: 1, value: null });
    await expect(followed).resolves.toBeUndefined();
    const refused = plugin().follow("Ann", "c2");
    fromHost({
      error: { code: "permission_denied", message: "not allowed" },
      id: 2,
      kind: "result",
      ok: false,
      v: 1,
    });
    await expect(refused).rejects.toMatchObject({ code: "permission_denied" });
  });

  it("tells the plugin's listeners each session event, until one unsubscribes", () => {
    const seen: unknown[] = [];
    const stop = plugin().onSessionEvent((session, event) => seen.push([session, event]));
    const live = { live: true, type: "live" };
    fromHost({ event: live, kind: "session-event", session: "Lead", v: 1 });
    stop();
    fromHost({ event: live, kind: "session-event", session: "Lead", v: 1 });
    fromHost({ event: live, kind: "session-event", session: "Lead", v: 1 }, {});
    expect(seen).toEqual([["Lead", live]]);
  });

  it("ignores a host frame whose fields are not the contract's", async () => {
    const themed = vi.fn();
    const changed = vi.fn();
    const events = vi.fn();
    plugin().onTheme(themed);
    plugin().onChanged(changed);
    plugin().onSessionEvent(events);
    fromHost({ ...INIT, theme: { colours: {}, scheme: "dark" } });
    expect(document.documentElement.getAttribute("data-overlord-scheme")).toBeNull();
    fromHost(INIT);
    fromHost({ kind: "theme", theme: { ...THEME, fonts: null }, v: 1 });
    fromHost({ kind: "changed", topics: ["plugin", 7], v: 1 });
    fromHost({ event: null, kind: "session-event", session: "Lead", v: 1 });
    fromHost({ event: {}, kind: "session-event", session: 3, v: 1 });
    fromHost({ event: {}, kind: "session-event", session: "Lead", v: 1 });
    fromHost({
      event: { live: "yes", type: "live" },
      kind: "session-event",
      session: "Lead",
      v: 1,
    });
    fromHost({ event: { type: "entry" }, kind: "session-event", session: "Lead", v: 1 });
    fromHost({ event: { reason: 3, type: "reset" }, kind: "session-event", session: "Lead", v: 1 });
    expect(themed).not.toHaveBeenCalled();
    expect(changed).not.toHaveBeenCalled();
    expect(events).not.toHaveBeenCalled();
    await expect(plugin().ready).resolves.toMatchObject({ kind: "init" });
  });

  it("rejects with the defaults when the host's error is not one it can read", async () => {
    const refused = plugin().follow("Ann", "c2");
    const [sent] = parent.postMessage.mock.calls.at(-1) as [{ id: number }];
    fromHost({ error: { code: 4, reason: "scope" }, id: sent.id, kind: "result", ok: false, v: 1 });
    await expect(refused).rejects.toMatchObject({
      code: "unavailable",
      message: "The host refused.",
      reason: null,
      github: null,
    });
  });
});

it("the plugin SDK describes the contract version the host serves", () => {
  expect(SDK_CONTRACT).toEqual(CONTRACT);
});
