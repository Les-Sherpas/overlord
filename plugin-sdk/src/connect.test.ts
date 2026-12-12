import { expect, test as it } from "bun:test";
import type { PluginBridgeErrorReason } from "./contract.gen.ts";
import { connect, PluginKitMissingError, PluginRequestError } from "./index.ts";
import type { KitWindow, OverlordPlugin } from "./kit.ts";
import { fakeHost } from "./testing/fakeHost.ts";

it("connect resolves the init frame and forwards requests to the kit", async () => {
  const fake = fakeHost({
    grants: [{ kind: "sessions.read" }],
    host: { overlord_version: "9.9.9" },
    ops: { "sessions.list": () => ({ sessions: [] }) },
    workspace: "Lab",
  });
  const host = await connect({ overlordPlugin: fake.kit } satisfies KitWindow);
  expect(host.plugin.workspace.name).toBe("Lab");
  expect(host.host.overlord_version).toBe("9.9.9");
  expect(host.grants).toEqual(["sessions.read"]);
  expect(host.permissions).toEqual([{ kind: "sessions.read" }]);
  await host.setBadge(2, "pages");
  expect(fake.badge).toEqual({ count: 2, label: "pages" });
  expect(await host.call("sessions.list")).toEqual({ sessions: [] });
});

it("connect gives no permissions when the host's init carries none", async () => {
  const fake = fakeHost();
  const { permissions: _, ...init } = await fake.kit.ready;
  const host = await connect({ overlordPlugin: { ...fake.kit, ready: Promise.resolve(init) } });
  expect(host.permissions).toEqual([]);
});

it("connect rejects with PluginKitMissingError when no kit is injected", async () => {
  const outside: KitWindow = {};
  await expect(connect(outside)).rejects.toBeInstanceOf(PluginKitMissingError);
});

it("a kit refusal reaches the plugin as PluginRequestError with its code and reason", async () => {
  const reason: PluginBridgeErrorReason = { granted: ["repo"], kind: "missing_scope" };
  const refused = Object.assign(new Error("no scope"), {
    code: "permission_denied",
    name: "PluginRequestError",
    reason,
  });
  const kit: OverlordPlugin = { ...fakeHost().kit, call: () => Promise.reject(refused) };
  const host = await connect({ overlordPlugin: kit });
  const failure = await host.call("github.graphql").catch((error: unknown) => error);
  expect(failure).toBeInstanceOf(PluginRequestError);
  expect((failure as PluginRequestError).code).toBe("permission_denied");
  expect((failure as PluginRequestError).reason).toEqual(reason);
});
