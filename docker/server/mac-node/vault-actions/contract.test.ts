import { expect, test as it } from "bun:test";
import { type ActionRequest, parseActionRequest, receipt } from "./contract.ts";
import { ItemRef, type LocalAuthorization, SecretHandle } from "./local.ts";

const wire = {
  version: 1,
  operationId: "12".repeat(16),
  selectionId: "34".repeat(16),
  provider: "1password",
  action: "save_new",
};
const canary = "synthetic--only-at-local-sink";

function localRequest(): ActionRequest {
  const request = parseActionRequest(wire);
  if (!request) {
    throw new Error("test request is malformed");
  }
  return request;
}

it("old clients, leaked native fields, and non-correlation IDs never become actions", () => {
  expect(parseActionRequest({ ...wire, version: 0 })).toBeUndefined();
  expect(parseActionRequest({ ...wire, operationId: `${wire.operationId}\n` })).toBeUndefined();
  expect(parseActionRequest({ ...wire, selectionId: "v".repeat(26) })).toBeUndefined();
  expect(parseActionRequest({ ...wire, action: "create_and_share" })).toBeUndefined();
  for (const field of ["password", "url", "recipient", "item", "handle", "argv", "sql"]) {
    expect(parseActionRequest({ ...wire, [field]: canary })).toBeUndefined();
  }
});

it("a receipt copies only its typed evidence even when its source has a URL, error or stdout", () => {
  const untrusted = {
    state: "saved",
    evidence: "provider_receipt",
    stdout: canary,
    error: canary,
    url: `https://example.invalid/${canary}`,
  } as const;
  const frame = JSON.stringify(receipt(localRequest(), untrusted));
  expect(frame).not.toContain(canary);
  expect(frame).not.toContain(wire.selectionId);
  expect(JSON.parse(frame)).toEqual({
    version: 1,
    operationId: wire.operationId,
    provider: "1password",
    action: "save_new",
    outcome: { state: "saved", evidence: "provider_receipt" },
  });
});

it("item identities and handle values cannot be serialized even on a caller's lost-reply path", async () => {
  const identity = ItemRef.onePassword(
    { accountId: "a".repeat(26), vaultId: "b".repeat(26) },
    "c".repeat(26),
  );
  expect(identity).toBeDefined();
  expect(() => JSON.stringify({ identity })).toThrow("local-only");
  const ctrl = new AbortController();
  const authorization: LocalAuthorization = {
    request: localRequest(),
    nodeId: "test-node",
    workspace: "test-workspace",
    session: "test-main",
    signal: ctrl.signal,
    valid: () => !ctrl.signal.aborted,
  };
  const bytes = new TextEncoder().encode(canary);
  const handle = SecretHandle.create(bytes, authorization, "save");
  if (!handle) {
    throw new Error("test handle refused");
  }
  expect(() => JSON.stringify({ handle })).toThrow("local-only");
  await expect(
    handle.use(authorization, "save", (input) => {
      if (new TextDecoder().decode(input) !== canary) {
        throw new Error("consumer received the wrong input");
      }
      return Promise.reject(new Error("synthetic lost reply"));
    }),
  ).rejects.toThrow("lost reply");
  expect(bytes.every((byte) => byte === 0)).toBe(true);
  expect(
    await handle.use(authorization, "save", () => Promise.resolve("must not run")),
  ).toBeUndefined();
});

it("copied authority, a different purpose, and revocation do not resolve native values", async () => {
  const ctrl = new AbortController();
  const authorization: LocalAuthorization = {
    request: localRequest(),
    nodeId: "test-node",
    workspace: "test-workspace",
    session: "test-main",
    signal: ctrl.signal,
    valid: () => !ctrl.signal.aborted,
  };
  const encode = () => new TextEncoder().encode(canary);
  expect(SecretHandle.create(encode(), authorization, "authenticate_dba")).toBeUndefined();
  const sameMetadata = SecretHandle.create(encode(), authorization, "save");
  const revoked = SecretHandle.create(encode(), authorization, "save");
  const fail = (): Promise<string> => Promise.reject(new Error("unauthorized sink called"));
  expect(await sameMetadata?.use({ ...authorization }, "save", fail)).toBeUndefined();
  ctrl.abort();
  expect(await revoked?.use(authorization, "save", fail)).toBeUndefined();
});
