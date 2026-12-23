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

it("recovery bytes are scoped to one provider, vault, item, revision and field", async () => {
  const vault = { accountId: "a".repeat(26), vaultId: "b".repeat(26) };
  const id = "c".repeat(26);
  const otherId = "d".repeat(26);
  const ref = ItemRef.onePassword(vault, id)!;
  const snapshot = { ref, revision: 1 };
  const authorization: LocalAuthorization = {
    request: { ...localRequest(), action: "rotate_database" },
    nodeId: "test-node",
    workspace: "test-workspace",
    session: "test-main",
    signal: new AbortController().signal,
    valid: () => true,
  };
  const encode = () => new TextEncoder().encode(canary);
  const fail = async () => {
    throw new Error("unauthorized recovery sink called");
  };
  const bytes = encode();
  // @ts-expect-error Recovery cannot be minted through the generic API, even from JS.
  expect(SecretHandle.create(bytes, authorization, "rotate_and_verify")).toBeUndefined();
  expect(bytes.every((byte) => byte === 0)).toBe(true);

  const recoveryBytes = encode();
  const recovery = SecretHandle.createRecovery(recoveryBytes, authorization, snapshot, "password")!;
  // @ts-expect-error Recovery cannot be read through the generic API, even from JS.
  expect(await recovery.use(authorization, "rotate_and_verify", fail)).toBeUndefined();
  expect(recoveryBytes.every((byte) => byte === 0)).toBe(true);

  const uuid = "00000000-0000-0000-0000-000000000001";
  const wrongProvider = ItemRef.bitwarden(
    "https://example.invalid",
    uuid,
    { kind: "personal" },
    uuid,
  )!;
  const wrongSnapshots = [
    { ...snapshot, ref: wrongProvider },
    { ...snapshot, ref: ItemRef.onePassword({ ...vault, accountId: otherId }, id)! },
    { ...snapshot, ref: ItemRef.onePassword({ ...vault, vaultId: otherId }, id)! },
    { ...snapshot, ref: ItemRef.onePassword(vault, otherId)! },
    { ...snapshot, revision: 2 },
  ];
  for (const [claimed, field] of [
    ...wrongSnapshots.map((candidate) => [candidate, "password"] as const),
    [snapshot, "username"] as const,
  ]) {
    const input = encode();
    const handle = SecretHandle.createRecovery(input, authorization, snapshot, "password")!;
    expect(await handle.consumeRecovery(authorization, claimed, field, fail)).toBeUndefined();
    expect(input.every((byte) => byte === 0)).toBe(true);
    expect(await handle.consumeRecovery(authorization, snapshot, "password", fail)).toBeUndefined();
  }

  const mutable = { ...snapshot };
  const staged = SecretHandle.createRecovery(encode(), authorization, mutable, "password")!;
  mutable.revision++;
  expect(await staged.consumeRecovery(authorization, mutable, "password", fail)).toBeUndefined();
});

it("local abort wipes recovery bytes while their one authorized consumer is in flight", async () => {
  const ctrl = new AbortController();
  const authorization: LocalAuthorization = {
    request: { ...localRequest(), action: "rotate_database" },
    nodeId: "test-node",
    workspace: "test-workspace",
    session: "test-main",
    signal: ctrl.signal,
    valid: () => true,
  };
  const snapshot = {
    ref: ItemRef.onePassword(
      { accountId: "a".repeat(26), vaultId: "b".repeat(26) },
      "c".repeat(26),
    )!,
    revision: 1,
  };
  const bytes = new TextEncoder().encode(canary);
  const handle = SecretHandle.createRecovery(bytes, authorization, snapshot, "password")!;
  const consuming = handle.consumeRecovery(authorization, snapshot, "password", async (input) => {
    expect(new TextDecoder().decode(input)).toBe(canary);
    await Promise.resolve();
    expect(input.every((byte) => byte === 0)).toBe(true);
  });
  ctrl.abort();
  expect(bytes.every((byte) => byte === 0)).toBe(true);
  await consuming;
});
