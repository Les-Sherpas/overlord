import { expect, test as it } from "bun:test";
import type {
  PluginBridgeErrorReason,
  PluginGithubFailure,
  PluginSessionEvent,
  PluginTopic,
} from "../contract.gen.ts";
import { PluginRequestError } from "../errors.ts";
import { CONTRACT } from "../kit.ts";
import { DEFAULT_THEME, fakeHost } from "./fakeHost.ts";

async function refusalOf(request: Promise<unknown>): Promise<PluginRequestError> {
  const failure = await request.then(
    () => null,
    (error: unknown) => error,
  );
  expect(failure).toBeInstanceOf(PluginRequestError);
  return failure as PluginRequestError;
}

it("fakeHost names the workspace it was given and serves the SDK's contract", async () => {
  const host = fakeHost({ workspace: "Lab" });
  expect(host.plugin.workspace.name).toBe("Lab");
  expect(host.host.contract).toEqual(CONTRACT);
  expect((await host.kit.ready).plugin.workspace.name).toBe("Lab");
});

it("fakeHost records the last badge and subtitle the screen set", async () => {
  const host = fakeHost();
  expect(host.badge).toBeNull();
  await host.setBadge(3, "pages wait");
  await host.setSubtitle("Lab");
  await host.setSubtitle(null);
  expect(host.badge).toEqual({ count: 3, label: "pages wait" });
  expect(host.subtitle).toBeNull();
});

it("refuseNext rejects one request with its code, reason and GitHub failure, and then recovers", async () => {
  const host = fakeHost({ ops: { "workspace.get": () => ({ name: "Lab" }) } });
  host.refuseNext("rate_limited", "slow down");
  expect((await refusalOf(host.setBadge(1, "x"))).code).toBe("rate_limited");
  await host.setBadge(1, "x");
  expect(host.badge).toEqual({ count: 1, label: "x" });
  const reason: PluginBridgeErrorReason = { granted: [], kind: "missing_scope" };
  const github: PluginGithubFailure = { kind: "bad_credentials", token: { kind: "plugin" } };
  host.refuseNext("upstream", "GitHub said no", reason, github);
  const refused = await refusalOf(host.call("workspace.get"));
  expect(refused.reason).toEqual(reason);
  expect(refused.github).toEqual(github);
  expect(host.calls).toEqual([]);
  expect(await host.call("workspace.get")).toEqual({ name: "Lab" });
});

it("emitTheme changes the theme and reaches listeners until they unsubscribe", () => {
  const host = fakeHost();
  const seen: string[] = [];
  const stop = host.onTheme((theme) => seen.push(theme.scheme));
  host.emitTheme({ ...DEFAULT_THEME, scheme: "dark" });
  stop();
  host.emitTheme(DEFAULT_THEME);
  expect(seen).toEqual(["dark"]);
  expect(host.theme.scheme).toBe("light");
});

it("call runs the test's answer with the params and records each call the host ran", async () => {
  const host = fakeHost({
    grants: [{ kind: "tickets.read" }],
    ops: { "tickets.get": (params) => ({ slug: params["slug"] }) },
  });
  expect(await host.call("tickets.get", { slug: "a" })).toEqual({ slug: "a" });
  expect(host.calls).toEqual([{ op: "tickets.get", params: { slug: "a" } }]);
});

it("fetch needs no grant, runs the net.fetch answer with the url and the init, and records the call", async () => {
  const answer = { body: "{}", headers: {}, status: 200 };
  const host = fakeHost({ ops: { "net.fetch": () => answer } });
  expect(await host.fetch("https://api.example.com/x", { method: "POST" })).toEqual(answer);
  expect(host.calls).toEqual([
    { op: "net.fetch", params: { method: "POST", url: "https://api.example.com/x" } },
  ]);
});

it("call refuses what the grants do not allow, as the host does, before any answer runs", async () => {
  let ran = 0;
  const host = fakeHost({
    grants: [{ kind: "files.read", paths: ["~/notes.md"] }],
    ops: {
      "files.read": () => {
        ran += 1;
        return { text: "" };
      },
    },
  });
  const unasked = await refusalOf(host.call("tickets.list"));
  expect(unasked.code).toBe("permission_denied");
  expect(unasked.message).toBe(
    "tickets.list needs the tickets.read permission, which was not allowed.",
  );
  expect((await refusalOf(host.call("files.read", { path: "~/other.md" }))).code).toBe(
    "permission_denied",
  );
  await host.call("files.read", { path: "~/notes.md" });
  expect(ran).toBe(1);
});

it("an answer that throws a PluginRequestError is the host's refusal", async () => {
  const host = fakeHost({
    ops: {
      "storage.get": () => {
        throw new PluginRequestError("not_found", "no such key");
      },
    },
  });
  expect((await refusalOf(host.call("storage.get", { key: "k" }))).code).toBe("not_found");
});

it("a call the test gave no answer for fails, naming the operation to add", async () => {
  const failure = await fakeHost()
    .call("workspace.get")
    .catch((error: unknown) => error);
  expect(failure).not.toBeInstanceOf(PluginRequestError);
  expect((failure as Error).message).toContain('ops: { "workspace.get"');
});

it("subscribe keeps the topics, and emitChanged relays only the subscribed ones, once each", async () => {
  const host = fakeHost({ grants: [{ kind: "sessions.read" }] });
  const seen: PluginTopic[][] = [];
  host.onChanged((topics) => seen.push([...topics]));
  host.emitChanged(["sessions"]);
  await host.subscribe(["sessions", "plugin"]);
  expect(host.subscribed).toEqual(["sessions", "plugin"]);
  host.emitChanged(["todos", "sessions", "sessions", "plugin"]);
  host.emitChanged(["todos"]);
  expect(seen).toEqual([["sessions", "plugin"]]);
});

it("a subscribe to an ungranted topic is refused whole and keeps the earlier set", async () => {
  const host = fakeHost({ grants: [{ kind: "sessions.read" }] });
  await host.subscribe(["sessions"]);
  const refused = await refusalOf(host.subscribe(["sessions", "todos"]));
  expect(refused.message).toContain("todos");
  expect(host.subscribed).toEqual(["sessions"]);
});

it("follow needs a transcript.read covering the session; events reach only followed sessions", async () => {
  const host = fakeHost({ grants: [{ kind: "transcript.read", sessions: "main" }], main: "Lead" });
  const seen: [string, PluginSessionEvent][] = [];
  host.onSessionEvent((session, event) => seen.push([session, event]));
  expect((await refusalOf(host.follow("Ann", "c0"))).code).toBe("permission_denied");
  await host.follow("Lead", "c1");
  expect(host.follows).toEqual([{ after: "c1", session: "Lead" }]);
  host.emitSessionEvent("Ann", { live: true, type: "live" });
  host.emitSessionEvent("Lead", { live: true, type: "live" });
  expect(seen).toEqual([["Lead", { live: true, type: "live" }]]);
});

it("openUrl and openArtifact record what opened, and refuse an ungranted origin or artifacts.read", async () => {
  const host = fakeHost({
    grants: [{ kind: "links", origins: ["https://github.com"] }, { kind: "artifacts.read" }],
  });
  await host.openUrl("https://github.com/x");
  await host.openArtifact("a1");
  expect((await refusalOf(host.openUrl("https://evil.example/"))).code).toBe("permission_denied");
  expect(host.openedUrls).toEqual(["https://github.com/x"]);
  expect(host.openedArtifacts).toEqual(["a1"]);
  expect((await refusalOf(fakeHost().openArtifact("a1"))).code).toBe("permission_denied");
});

it("cite records the rows cited and is refused without chat.cite", async () => {
  const host = fakeHost({ grants: [{ kind: "chat.cite" }] });
  await host.cite({ ref: "a", title: "A", facts: ["f"] });
  expect(host.cited).toEqual([{ facts: ["f"], ref: "a", title: "A" }]);
  expect((await refusalOf(fakeHost().cite({ ref: "a", title: "A" }))).code).toBe(
    "permission_denied",
  );
});

it("the kit view shares the fake's state and rejects with the same refusals", async () => {
  const host = fakeHost();
  await host.kit.setSubtitle("from the kit");
  expect(host.subtitle).toBe("from the kit");
  expect((await refusalOf(host.kit.openUrl("https://github.com/"))).code).toBe("permission_denied");
});
