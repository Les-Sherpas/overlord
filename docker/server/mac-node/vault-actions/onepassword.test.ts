import assert from "node:assert/strict";
import { test as it } from "node:test";
import {
  AllowedRecipientType,
  AllowedType,
  type Item,
  ItemCategory,
  type ItemCreateParams,
  ItemFieldType,
  type ItemOverview,
  type ItemShareAccountPolicy,
  ItemShareDuration,
  ItemState,
  type ValidRecipient,
} from "@1password/sdk";
import {
  ACTION_VERSION,
  type ActionRequest,
  operationId,
  receipt,
  SHARE_TTL_SECONDS,
  selectionId,
} from "./contract.ts";
import { ItemRef, type LocalAuthorization, SecretHandle } from "./local.ts";
import {
  connectDesktopOnePassword,
  OnePasswordAdapter,
  type OnePasswordCheckpoint,
  type OnePasswordDeliveryEvidence,
  type OnePasswordProfile,
  type OnePasswordSdk,
  type OnePasswordShareCapability,
  type OnePasswordShareSelection,
} from "./onepassword.ts";

const scope = { accountId: "a".repeat(26), vaultId: "b".repeat(26) };
const id = "c".repeat(26);
const ref = ItemRef.onePassword(scope, id)!;
const draft = { title: "Synthetic recovery", username: "synthetic-user" };
const secretText = "synthetic-password-canary";
const mailbox = "controlled-inbox@example.invalid";
const alternate = "other-inbox@example.invalid";
const link = `https://share.1password.com/s#${"X".repeat(43)}`;
const poison = `fake raw provider error: ${secretText} ${mailbox} ${link}`;
const selection = {
  snapshot: { ref, revision: 1 },
  mailbox,
  ttlSeconds: SHARE_TTL_SECONDS,
  viewLimit: 1,
} as const;

function request(action: ActionRequest["action"], serial = "a"): ActionRequest {
  return {
    version: ACTION_VERSION,
    operationId: operationId(serial.repeat(32))!,
    action,
    provider: "1password",
    selectionId: selectionId("1".repeat(32))!,
  };
}

function auth(
  req: ActionRequest,
  valid = () => true,
  signal = new AbortController().signal,
): LocalAuthorization {
  return {
    request: req,
    nodeId: "synthetic-node",
    workspace: "synthetic-workspace",
    session: "synthetic-session",
    valid,
    signal,
  };
}

function item(fields: Partial<Item> = {}): Item {
  const date = new Date("2026-01-01T00:00:00Z");
  return {
    id,
    vaultId: scope.vaultId,
    title: draft.title,
    category: ItemCategory.Login,
    version: 1,
    createdAt: date,
    updatedAt: date,
    notes: "",
    sections: [],
    tags: [],
    websites: [],
    files: [],
    fields: [
      { id: "username", title: "username", fieldType: ItemFieldType.Text, value: draft.username },
      { id: "password", title: "password", fieldType: ItemFieldType.Concealed, value: secretText },
    ],
    ...fields,
  };
}

function overview({
  id,
  title,
  vaultId,
  category,
  websites,
  tags,
  createdAt,
  updatedAt,
}: Item): ItemOverview {
  return {
    id,
    title,
    vaultId,
    category,
    websites,
    tags,
    createdAt,
    updatedAt,
    state: ItemState.Active,
  };
}

function synthetic(purpose: OnePasswordProfile["purpose"] = "ordinary") {
  const events: string[] = [];
  const shareInputs: Parameters<OnePasswordSdk["items"]["shares"]["create"]>[] = [];
  const saves: ItemCreateParams[] = [];
  const sends: string[] = [];
  const state = {
    current: item(),
    listed: [] as ItemOverview[],
    policy: {
      maxExpiry: ItemShareDuration.SevenDays,
      defaultExpiry: ItemShareDuration.OneDay,
      allowedTypes: [AllowedType.Authenticated, AllowedType.Public],
      allowedRecipientTypes: [AllowedRecipientType.Email, AllowedRecipientType.Domain],
      files: { allowed: false, maxSize: 0 },
    } as ItemShareAccountPolicy,
    recipients: [{ type: "Email", parameters: { email: mailbox } }] as ValidRecipient[],
    routeId: "private-route",
    routeMailbox: mailbox,
    routePresent: true,
    routeGeneration: 1,
    routeValid: () => true,
    eligible: true,
    blacklist: "clear" as "clear" | "blocked" | undefined,
    saveReplyLost: false,
    shareReplyLost: false,
    onShare: undefined as (() => void) | undefined,
    onPolicy: undefined as (() => void) | undefined,
    link,
    send: async (): Promise<OnePasswordDeliveryEvidence | undefined> => ({
      kind: "accepted",
      mailbox,
    }),
  };
  const sdk: OnePasswordSdk = {
    items: {
      async list(vaultId, ...filters) {
        assert.equal(vaultId, scope.vaultId);
        assert.deepEqual(filters, [{ type: "ByState", content: { active: true, archived: true } }]);
        return state.listed;
      },
      async get(vaultId, itemId) {
        assert.equal(vaultId, scope.vaultId);
        assert.equal(itemId, id);
        events.push("get");
        return state.current;
      },
      async create(params) {
        events.push("save");
        saves.push(params);
        state.current = item({
          vaultId: params.vaultId,
          title: params.title,
          category: params.category,
          tags: params.tags!,
          fields: params.fields!,
        });
        state.listed.push(overview(state.current));
        if (state.saveReplyLost) {
          throw new Error(poison);
        }
        return state.current;
      },
      shares: {
        async getAccountPolicy(vaultId, itemId) {
          assert.equal(vaultId, scope.vaultId);
          assert.equal(itemId, id);
          events.push("policy");
          state.onPolicy?.();
          return state.policy;
        },
        async validateRecipients(policy, recipients) {
          assert.equal(policy, state.policy);
          assert.deepEqual(recipients, [mailbox]);
          events.push("recipients");
          return state.recipients;
        },
        async create(...args) {
          events.push("create_share");
          shareInputs.push(args);
          state.onShare?.();
          if (state.shareReplyLost) {
            throw new Error(poison);
          }
          return state.link;
        },
      },
    },
  };
  const profile = { vault: scope, purpose, checkBlacklist: async () => state.blacklist };
  const sharing: OnePasswordShareCapability = {
    async checkEligibility() {
      return state.eligible ? { revision: "synthetic-test-proof" } : undefined;
    },
    async privateRoute(destination) {
      assert.equal(destination, mailbox);
      if (!state.routePresent) {
        return;
      }
      const { routeId, routeMailbox, routeGeneration } = state;
      return {
        id: routeId,
        mailbox: routeMailbox,
        verifiedPrivateMailbox: true,
        valid: () =>
          state.routePresent &&
          state.routeGeneration === routeGeneration &&
          state.routeId === routeId &&
          state.routeMailbox === routeMailbox &&
          state.routeValid(),
        async send(url) {
          events.push("send");
          sends.push(url);
          return state.send();
        },
      };
    },
  };
  const adapter = new OnePasswordAdapter(sdk, profile, sharing);
  const checkpoint: OnePasswordCheckpoint = async (stage) => {
    events.push(`journal:${stage}`);
    return true;
  };
  return { sdk, adapter, profile, state, events, sends, shareInputs, saves, checkpoint };
}

async function approvalFor(
  adapter: OnePasswordAdapter,
  req: ActionRequest,
  selected: OnePasswordShareSelection = selection,
) {
  const prepared = await adapter.prepareShare(req, selected);
  assert.ok(prepared.ok);
  return prepared.value;
}

function assertRedacted(serialized: string) {
  for (const canary of [
    secretText,
    mailbox,
    alternate,
    link,
    poison,
    draft.title,
    scope.vaultId,
    id,
  ]) {
    assert.equal(serialized.includes(canary), false);
  }
}

const confirmed = {
  state: "share_created",
  ttlSeconds: SHARE_TTL_SECONDS,
  transport: "accepted",
  recipient: "unobservable",
} as const;

it("save is a single exact-vault create; another request cannot overwrite or silently reuse the item", async () => {
  const { adapter, checkpoint, saves, events } = synthetic();
  const req = request("save_new");
  const authorization = auth(req);
  const bytes = new TextEncoder().encode(secretText);
  const secret = SecretHandle.create(bytes, authorization, "save")!;
  const result = await adapter.saveNew({ authorization, draft, secret, checkpoint });
  assert.deepEqual(result.outcome, { state: "saved", evidence: "provider_receipt" });
  if (!("snapshot" in result)) {
    assert.fail("missing local-only saved snapshot");
  }
  assert.deepEqual(result.snapshot.ref.onePasswordIdentity(), { vault: scope, itemId: id });
  assert.equal(result.snapshot.revision, 1);
  assert.throws(() => JSON.stringify(result.snapshot));
  assert.deepEqual(events, ["journal:save", "save"]);
  assert.equal(saves[0]?.vaultId, scope.vaultId);
  assert.deepEqual(saves[0]?.tags, [`overlord-vault-op-${req.operationId}`]);
  assert.ok(bytes.every((byte) => byte === 0));
  assertRedacted(JSON.stringify(receipt(req, result.outcome)));

  const duplicate = auth(request("save_new", "b"));
  const next = SecretHandle.create(new TextEncoder().encode(secretText), duplicate, "save")!;
  assert.deepEqual(
    (
      await adapter.saveNew({
        authorization: duplicate,
        draft: { ...draft, title: draft.title.toUpperCase() },
        secret: next,
        checkpoint,
      })
    ).outcome,
    { state: "refused", code: "item_exists" },
  );
  assert.equal(saves.length, 1);
});

it("revocation between checkpoint completion and SDK dispatch refuses without a save attempt", async () => {
  const { adapter, saves } = synthetic();
  let scopeLive = true;
  const authorization = auth(request("save_new"), () => scopeLive);
  const bytes = new TextEncoder().encode(secretText);
  const secret = SecretHandle.create(bytes, authorization, "save");
  assert.ok(secret);
  const checkpoint: OnePasswordCheckpoint = (stage) => {
    assert.equal(stage, "save");
    // Run after the checkpoint's own await continuation but before the
    // save continuation that can call the provider.
    queueMicrotask(() =>
      queueMicrotask(() => {
        scopeLive = false;
      }),
    );
    return Promise.resolve(true);
  };
  assert.deepEqual((await adapter.saveNew({ authorization, draft, secret, checkpoint })).outcome, {
    state: "refused",
    code: "scope_revoked",
  });
  assert.equal(saves.length, 0);
});

it("lost save acknowledgment reconciles only unique exact-scope original tagged metadata", async () => {
  const { adapter, checkpoint, saves, state } = synthetic();
  const req = request("save_new");
  const authorization = auth(req);
  const secret = SecretHandle.create(new TextEncoder().encode(secretText), authorization, "save")!;
  state.saveReplyLost = true;
  const result = await adapter.saveNew({ authorization, draft, secret, checkpoint });
  const unknown = { state: "unknown", stage: "save" };
  assert.deepEqual(result.outcome, unknown);
  assertRedacted(JSON.stringify(receipt(req, result.outcome)));
  const scan = { authorization: auth(req), operationId: req.operationId, draft };
  assert.deepEqual((await adapter.reconcileSave(scan)).outcome, {
    state: "saved",
    evidence: "reconciled",
  });
  const [original] = state.listed;
  state.listed = [overview(item())];
  assert.deepEqual(
    (await adapter.reconcileSave(scan)).outcome,
    unknown,
    "title is never recovery evidence",
  );
  state.listed = [original!, { ...original!, id: "d".repeat(26) }];
  assert.deepEqual(
    (await adapter.reconcileSave(scan)).outcome,
    unknown,
    "an ambiguous tag is never recovery evidence",
  );
  state.listed = [original!];
  state.current = { ...state.current, version: 2 };
  assert.deepEqual(
    (await adapter.reconcileSave(scan)).outcome,
    unknown,
    "a revised secret is not the created snapshot",
  );
  assert.equal(saves.length, 1);
});

it("a lost private recovery save cannot be reconciled or shared as an ordinary item", async () => {
  const { adapter, checkpoint, events, profile, sends, shareInputs, saves, state } =
    synthetic("private_recovery");
  profile.purpose = "ordinary";
  const requestSave = request("save_new");
  const authorization = auth(requestSave);
  const secret = SecretHandle.create(new TextEncoder().encode(secretText), authorization, "save")!;
  state.saveReplyLost = true;
  const unknown = { state: "unknown", stage: "save" };
  assert.deepEqual(
    (await adapter.saveNew({ authorization, draft, secret, checkpoint, privateRecovery: true }))
      .outcome,
    unknown,
  );
  assert.deepEqual(saves[0]?.tags, [
    `overlord-vault-op-${requestSave.operationId}`,
    "overlord-private-recovery",
  ]);

  const scan = { authorization: auth(requestSave), operationId: requestSave.operationId, draft };
  assert.deepEqual((await adapter.reconcileSave(scan)).outcome, {
    state: "refused",
    code: "recovery_not_confirmed",
  });
  const privateScan = { ...scan, privateRecovery: true } as const;
  const saved = state.current;
  state.current = { ...saved, tags: [...saved.tags, "unexpected-tag"] };
  assert.deepEqual((await adapter.reconcileSave(privateScan)).outcome, unknown);
  state.current = saved;
  const recovered = await adapter.reconcileSave(privateScan);
  assert.deepEqual(recovered.outcome, { state: "saved", evidence: "reconciled" });
  assert.ok("snapshot" in recovered);

  const req = request("share_recipient");
  const shareAuth = auth(req);
  const selected = { ...selection, snapshot: recovered.snapshot };
  const denial = { ok: false, code: "recovery_not_confirmed" };
  state.current = {
    ...saved,
    version: 2,
    tags: saved.tags.filter((tag) => tag !== "overlord-private-recovery"),
  };
  assert.deepEqual(await adapter.select(recovered.snapshot.ref, shareAuth), denial);
  assert.deepEqual(
    await adapter.prepareShare(req, { ...selected, snapshot: { ref, revision: 2 } }),
    denial,
  );
  assert.ok(!events.includes("journal:create_share"));
  assert.deepEqual(shareInputs, []);
  assert.deepEqual(sends, []);

  const privateSelection = { ...selected, privateRecovery: true } as const;
  state.current = saved;
  const mismatched = await approvalFor(adapter, req, privateSelection);
  state.current = {
    ...saved,
    tags: saved.tags.filter((tag) => tag !== "overlord-private-recovery"),
  };
  assert.deepEqual(
    await adapter.shareRecipient({ authorization: shareAuth, approval: mismatched, checkpoint }),
    { state: "refused", code: "recovery_not_confirmed" },
  );
  state.current = saved;
  const handoff = await approvalFor(adapter, req, privateSelection);
  assert.deepEqual(
    await adapter.shareRecipient({ authorization: shareAuth, approval: handoff, checkpoint }),
    confirmed,
  );
});

it("rotation may resolve only the fixed password from a live exact staged snapshot", async () => {
  const { adapter, state } = synthetic("private_recovery");
  const authorization = auth(request("rotate_database"));
  assert.deepEqual(await adapter.recoverySecret(selection.snapshot, authorization), {
    ok: false,
    code: "recovery_not_confirmed",
  });
  state.current.tags.push(`overlord-vault-op-${request("save_new").operationId}`);
  assert.deepEqual(await adapter.recoverySecret(selection.snapshot, authorization), {
    ok: false,
    code: "recovery_not_confirmed",
  });
  state.current.tags.unshift("overlord-private-recovery");
  const result = await adapter.recoverySecret(selection.snapshot, authorization);
  assert.ok(result.ok);
  const exact = { ref: ItemRef.onePassword(scope, id)!, revision: 1 };
  assert.equal(
    await result.value.consumeRecovery(authorization, exact, "password", async (bytes) =>
      new TextDecoder().decode(bytes),
    ),
    secretText,
  );
  assert.equal(
    await result.value.consumeRecovery(authorization, exact, "password", async () =>
      assert.fail("consumed secret"),
    ),
    undefined,
  );

  const recoveryItem = state.current;
  for (const change of [{ id: "d".repeat(26) }, { version: 2 }]) {
    state.current = { ...recoveryItem, ...change };
    assert.deepEqual(await adapter.recoverySecret(exact, authorization), {
      ok: false,
      code: "stale_snapshot",
    });
  }
  state.current = {
    ...recoveryItem,
    fields: recoveryItem.fields.map((field) =>
      field.id === "password" ? { ...field, id: "different-password" } : field,
    ),
  };
  assert.deepEqual(await adapter.recoverySecret(exact, authorization), {
    ok: false,
    code: "unsupported_item",
  });
});

it("approval is metadata-only, then the exact item and literal email get one hour and one view", async () => {
  const { state, adapter, checkpoint, events, shareInputs, sends } = synthetic();
  const req = request("share_recipient");
  const approval = await approvalFor(adapter, req);
  assert.deepEqual(events, ["policy", "recipients"]);
  assert.throws(() => JSON.stringify(approval));
  const result = await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint });
  assert.deepEqual(result, confirmed);
  assert.deepEqual(events.slice(2), [
    "get",
    "policy",
    "recipients",
    "journal:create_share",
    "get",
    "create_share",
    "journal:share_created",
    "journal:deliver",
    "send",
  ]);
  const [snapshot, policy, params] = shareInputs[0]!;
  assert.equal(snapshot, state.current);
  assert.equal(policy, state.policy);
  assert.deepEqual(params, {
    recipients: [{ type: "Email", parameters: { email: mailbox } }],
    expireAfter: ItemShareDuration.OneHour,
    oneTimeOnly: true,
  });
  assert.deepEqual(sends, [link]);
  assertRedacted(JSON.stringify(receipt(req, result)));
});

it("revocation during the account-policy lookup prevents recipient validation", async () => {
  for (const phase of ["prepare", "dispatch"] as const) {
    const { state, adapter, checkpoint, events } = synthetic();
    const req = request("share_recipient");
    const controller = new AbortController();
    const revokeOnPolicy = () => controller.abort();
    if (phase === "prepare") {
      state.onPolicy = revokeOnPolicy;
      assert.deepEqual(await adapter.prepareShare(req, selection, controller.signal), {
        ok: false,
        code: "scope_revoked",
      });
      assert.deepEqual(events, ["policy"]);
    } else {
      const approval = await approvalFor(adapter, req);
      state.onPolicy = revokeOnPolicy;
      const outcome = await adapter.shareRecipient({
        authorization: auth(req, () => true, controller.signal),
        approval,
        checkpoint,
      });
      assert.deepEqual(outcome, { state: "refused", code: "scope_revoked" });
      assert.deepEqual(events.slice(2), ["get", "policy"]);
    }
  }
});

it("an item edited during the durable dispatch checkpoint never mints", async () => {
  for (const drift of ["revision", "content"] as const) {
    const { state, adapter, checkpoint, events, sends, shareInputs } = synthetic();
    const req = request("share_recipient");
    const approval = await approvalFor(adapter, req);
    const outcome = await adapter.shareRecipient({
      authorization: auth(req),
      approval,
      checkpoint: async (stage) => {
        const persisted = await checkpoint(stage);
        if (stage === "create_share") {
          if (drift === "revision") {
            state.current = item({ version: 2 });
          } else {
            state.current.title = "Edited while recording dispatch";
          }
        }
        return persisted;
      },
    });
    assert.deepEqual(outcome, { state: "refused", code: "stale_snapshot" });
    assert.deepEqual(events.slice(-2), ["journal:create_share", "get"]);
    assert.deepEqual(shareInputs, []);
    assert.deepEqual(sends, []);
  }
});

it("requires present permission and the same provider policy approved before touching the dispatcher", async () => {
  for (const drift of ["policy", "permission"] as const) {
    const { state, adapter, checkpoint, events, shareInputs } = synthetic();
    const req = request("share_recipient");
    const approval = await approvalFor(adapter, req);
    if (drift === "policy") {
      state.policy = { ...state.policy, defaultExpiry: ItemShareDuration.OneHour };
    } else {
      state.eligible = false;
    }
    const result = await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint });
    assert.deepEqual(result, { state: "refused", code: "provider_policy" });
    assert.ok(!events.includes("journal:create_share"));
    assert.deepEqual(shareInputs, []);
  }
});

it("rejects inbox substitutions by either capability and never mints without transport", async () => {
  const { state, adapter, checkpoint, shareInputs } = synthetic();
  const req = request("share_recipient");
  const mismatch = { ok: false, code: "recipient_mismatch" };
  const noTransport = { ok: false, code: "transport_unavailable" };
  state.routePresent = false;
  assert.deepEqual(await adapter.prepareShare(req, selection), noTransport);
  state.routePresent = true;
  state.routeMailbox = alternate;
  assert.deepEqual(await adapter.prepareShare(req, selection), mismatch);
  state.routeMailbox = mailbox;
  for (const recipients of [
    [{ type: "Email", parameters: { email: alternate } }],
    [{ type: "Email", parameters: { email: mailbox.toUpperCase() } }],
    [{ type: "Domain", parameters: { domain: "example.invalid" } }],
    [],
  ] satisfies ValidRecipient[][]) {
    state.recipients = recipients;
    assert.deepEqual(await adapter.prepareShare(req, selection), mismatch);
  }
  state.recipients = [{ type: "Email", parameters: { email: mailbox } }];
  for (const drift of ["absent", "wrong-route", "invalid-permit", "unavailable-permit"] as const) {
    state.routePresent = true;
    state.routeId = "private-route";
    state.routeValid = () => true;
    const approval = await approvalFor(adapter, req);
    if (drift === "absent") {
      state.routePresent = false;
    } else if (drift === "wrong-route") {
      state.routeId = "different-private-route";
    } else {
      state.routeValid = () => {
        if (drift === "unavailable-permit") {
          throw new Error(poison);
        }
        return false;
      };
    }
    const result = await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint });
    assert.deepEqual(result, { state: "refused", code: "transport_unavailable" });
    assertRedacted(JSON.stringify(receipt(req, result)));
  }
  assert.deepEqual(shareInputs, []);
});

it("selection cannot retarget scope; revocation, stale revision, blocked item and OTP never mint", async () => {
  const { state, adapter, checkpoint, events, shareInputs } = synthetic();
  const req = request("share_recipient");
  const wrongAccount = ItemRef.onePassword({ ...scope, accountId: "e".repeat(26) }, id)!;
  assert.deepEqual(await adapter.select(wrongAccount, auth(req)), {
    ok: false,
    code: "invalid_selection",
  });
  assert.deepEqual(
    await adapter.select(
      ref,
      auth(req, () => false),
    ),
    { ok: false, code: "scope_revoked" },
  );
  assert.deepEqual(events, []);
  for (const code of ["stale_snapshot", "blacklisted", "unsupported_item"] as const) {
    state.current = item();
    state.blacklist = "clear";
    const approval = await approvalFor(adapter, req);
    if (code === "stale_snapshot") {
      state.current = item({ version: 2 });
    } else if (code === "blacklisted") {
      state.blacklist = "blocked";
    } else {
      state.current.fields.push({
        id: "otp",
        title: "OTP",
        fieldType: ItemFieldType.Totp,
        value: secretText,
      });
    }
    assert.deepEqual(
      await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint }),
      { state: "refused", code },
    );
  }
  assert.deepEqual(shareInputs, []);
});

it("ambiguous provider create never delivers/retries and a bogus URL never leaves the SDK boundary", async () => {
  for (const badReply of [
    undefined,
    `https://share.1password.com.example.invalid/s#${secretText}`,
    `${link}\n`,
  ]) {
    const { state, adapter, checkpoint, shareInputs, sends } = synthetic();
    const req = request("share_recipient");
    if (badReply === undefined) {
      state.shareReplyLost = true;
    } else {
      state.link = badReply;
    }
    const approval = await approvalFor(adapter, req);
    const result = await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint });
    assert.deepEqual(result, { state: "unknown", stage: "create_share" });
    assertRedacted(JSON.stringify(receipt(req, result)));
    assert.deepEqual(
      await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint }),
      { state: "refused", code: "approval_denied" },
    );
    assert.equal(shareInputs.length, 1);
    assert.deepEqual(sends, []);
  }
});

it("dispatcher refusal prevents mint; revocation during mint records creation without sending", async () => {
  const { state, adapter, checkpoint, events, sends, shareInputs } = synthetic();
  const req = request("share_recipient");
  const denied = await approvalFor(adapter, req);
  assert.deepEqual(
    await adapter.shareRecipient({
      authorization: auth(req),
      approval: denied,
      checkpoint: async () => false,
    }),
    { state: "refused", code: "storage_unavailable" },
  );
  assert.deepEqual(shareInputs, []);

  const canary = new AbortController();
  const approval = await approvalFor(adapter, req);
  state.onShare = () => canary.abort();
  const outcome = await adapter.shareRecipient({
    authorization: auth(req, () => true, canary.signal),
    approval,
    checkpoint,
  });
  assert.deepEqual(outcome, { ...confirmed, transport: "not_attempted" });
  assert.equal(events.at(-1), "journal:share_created");
  assert.deepEqual(sends, []);

  const another = await approvalFor(adapter, req);
  state.onShare = () => {
    state.routePresent = false;
  };
  assert.deepEqual(
    await adapter.shareRecipient({ authorization: auth(req), approval: another, checkpoint }),
    { ...confirmed, transport: "not_attempted" },
  );
  assert.equal(events.at(-1), "journal:share_created");
  assert.deepEqual(sends, []);
});

it("a route revoked inside or immediately after the dispatch checkpoint never mints", async () => {
  for (const timing of ["inside", "after"] as const) {
    const { state, adapter, checkpoint, events, sends, shareInputs } = synthetic();
    const req = request("share_recipient");
    const approval = await approvalFor(adapter, req);
    const outcome = await adapter.shareRecipient({
      authorization: auth(req),
      approval,
      checkpoint: async (stage) => {
        if (stage === "create_share" && timing === "inside") {
          state.routeValid = () => false;
        }
        const persisted = await checkpoint(stage);
        if (stage === "create_share" && timing === "after") {
          queueMicrotask(() => {
            state.routeGeneration++;
          });
        }
        return persisted;
      },
    });
    assert.deepEqual(outcome, { state: "refused", code: "transport_unavailable" });
    assert.equal(events.at(-1), "journal:create_share");
    assert.deepEqual(shareInputs, []);
    assert.deepEqual(sends, []);
  }
});

it("delivery cannot replace an invalidated mint permit with a new one", async () => {
  for (const invalidatedAt of ["share_created", "deliver"] as const) {
    const { state, adapter, checkpoint, events, sends, shareInputs } = synthetic();
    const req = request("share_recipient");
    const approval = await approvalFor(adapter, req);
    const outcome = await adapter.shareRecipient({
      authorization: auth(req),
      approval,
      checkpoint: async (stage) => {
        const persisted = await checkpoint(stage);
        if (stage === invalidatedAt) {
          state.routeGeneration++;
        }
        return persisted;
      },
    });
    assert.deepEqual(outcome, { ...confirmed, transport: "not_attempted" });
    assert.equal(events.at(-1), `journal:${invalidatedAt}`);
    assert.equal(shareInputs.length, 1);
    assert.deepEqual(sends, []);
  }
});

it("transport denial or lost acknowledgment preserves creation but never asserts delivery/open", async () => {
  const { state, adapter, checkpoint, sends } = synthetic();
  const req = request("share_recipient");
  const authorization = auth(req);
  for (const failedStage of ["share_created", "deliver"] as const) {
    const denied = await approvalFor(adapter, req);
    assert.deepEqual(
      await adapter.shareRecipient({
        authorization,
        approval: denied,
        checkpoint: async (stage) => stage !== failedStage,
      }),
      { ...confirmed, transport: "not_attempted" },
    );
  }
  assert.deepEqual(sends, []);
  state.send = async () => {
    throw new Error(poison);
  };
  const approval = await approvalFor(adapter, req);
  const lost = await adapter.shareRecipient({ authorization, approval, checkpoint });
  assert.deepEqual(lost, { ...confirmed, transport: "unknown" });
  assertRedacted(JSON.stringify(receipt(req, lost)));
  await adapter.shareRecipient({ authorization, approval, checkpoint });
  assert.deepEqual(sends, [link]);
});

it("only exact-mailbox correlated delivery is reported, not unsupported opened evidence", async () => {
  const { state, adapter, checkpoint } = synthetic();
  const req = request("share_recipient");
  for (const actual of [alternate, mailbox]) {
    // Extra fields from a transport do not become evidence or reach the receipt.
    const evidence = { kind: "delivered" as const, mailbox: actual, opened: true, raw: poison };
    state.send = async () => evidence;
    const approval = await approvalFor(adapter, req);
    const result = await adapter.shareRecipient({ authorization: auth(req), approval, checkpoint });
    assert.deepEqual(result, {
      ...confirmed,
      transport: actual === mailbox ? "delivered" : "unknown",
    });
    assertRedacted(JSON.stringify(receipt(req, result)));
  }
});

it("native constructor does not fall back to another authentication or to supplied SDK policy alone", async () => {
  const { sdk, profile } = synthetic();
  assert.deepEqual(await connectDesktopOnePassword(profile), { ok: false, code: "not_configured" });
  assert.deepEqual(
    await new OnePasswordAdapter(sdk, profile).prepareShare(request("share_recipient"), selection),
    { ok: false, code: "provider_policy" },
  );
});
