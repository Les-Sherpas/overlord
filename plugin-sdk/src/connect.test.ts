import { expect, test as it } from "bun:test";
import type { PluginBridgeErrorReason, PluginGithubFailure } from "./contract.gen.ts";
import { connect, PluginKitMissingError, PluginRequestError } from "./index.ts";
import type { KitWindow, OverlordPlugin } from "./kit.ts";
import { fakeHost } from "./testing/fakeHost.ts";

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

it("a kit refusal reaches the plugin as PluginRequestError with its code, reason and GitHub failure", async () => {
  const reason: PluginBridgeErrorReason = { granted: ["repo"], kind: "missing_scope" };
  const github: PluginGithubFailure = {
    granted: ["repo"],
    kind: "missing_scope",
    needed: ["read:project"],
    token: { kind: "account", name: null },
  };
  const refused = Object.assign(new Error("no scope"), {
    code: "permission_denied",
    github,
    name: "PluginRequestError",
    reason,
  });
  const kit: OverlordPlugin = { ...fakeHost().kit, call: () => Promise.reject(refused) };
  const host = await connect({ overlordPlugin: kit });
  const failure = await host.call("github.graphql").catch((error: unknown) => error);
  expect(failure).toBeInstanceOf(PluginRequestError);
  expect((failure as PluginRequestError).code).toBe("permission_denied");
  expect((failure as PluginRequestError).reason).toEqual(reason);
  expect((failure as PluginRequestError).github).toEqual(github);
});
