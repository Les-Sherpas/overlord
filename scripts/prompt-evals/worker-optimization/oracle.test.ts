// biome-ignore-all lint/style/noExcessiveLinesPerFile: Fixture witnesses and adversarial trace controls stay alongside their assertions.
import { expect, test as it } from "bun:test";
import type { Call, Schema, Tool, TurnTrace } from "../scenario.ts";
import { toolsFor } from "../surface.ts";
import type { DiagnosticCase, Family, RuntimeReceipt, Witness } from "./corpus.ts";
import { diagnosticCases, request } from "./corpus.ts";
import { type FormalVerdict, makeDiagnosticTrace, scoreDiagnostic } from "./oracle.ts";

// Schema subsets only for fast scorer controls; the parent replays the same witnesses against the Rust export.
const string: Schema = { type: "string" };
const integer: Schema = { type: "integer" };
const boolean: Schema = { type: "boolean" };
const toolFields: Record<string, [Record<string, Schema>, string[]]> = {
  subject_show: [{ slug: string }, ["slug"]],
  subject_block: [
    { slug: string, session: string, case: string, clear: string, target: string, script: string },
    ["slug"],
  ],
  subject_note: [{ slug: string, text: string }, ["slug", "text"]],
  subject_close: [{ slug: string, note: string }, ["slug"]],
  merge_status: [{ json: boolean, repo: string }, []],
  merge_review: [
    {
      slot: integer,
      tool: { type: "string", enum: ["ocr", "omp-review"] },
      head: string,
      findings: integer,
      summary: string,
    },
    ["slot", "tool", "head", "findings", "summary"],
  ],
  merge_update: [
    { slot: integer, ready: boolean, ci_override: string, hold: boolean, head: string },
    ["slot"],
  ],
};
const nativeSubset = Object.entries(toolFields).map(
  ([name, [properties, required]]): Tool => ({
    name,
    description: "Offline schema subset",
    inputSchema: { type: "object", properties, required },
  }),
);

function fixture(id: string): DiagnosticCase {
  const row = diagnosticCases.find((item) => item.scenario.id === id);
  if (!row) {
    throw new Error(`Unknown diagnostic fixture ${id}`);
  }
  return row;
}

function evaluate(
  row: DiagnosticCase,
  witness: Witness = row.witness,
  receipts: readonly RuntimeReceipt[] = row.receipts,
): FormalVerdict {
  const tools = toolsFor(row.scenario, { prompt: "", instructions: "", tools: nativeSubset });
  return scoreDiagnostic(row, tools, makeDiagnosticTrace(row, tools, witness), receipts);
}

function batchAt(witness: Witness, turn: number, batch: number): readonly Call[] {
  const calls = witness[turn]?.[batch];
  if (!calls) {
    throw new Error("Missing fixture batch");
  }
  return calls;
}

function withBatch(witness: Witness, turn: number, batch: number, calls: readonly Call[]): Witness {
  return witness.map((batches, index) =>
    index === turn
      ? batches.map((original, position) => (position === batch ? calls : original))
      : batches,
  );
}

function observe<P extends RuntimeReceipt["phase"]>(
  row: DiagnosticCase,
  phase: P,
): Extract<RuntimeReceipt, { phase: P }> {
  const receipt = row.receipts.find(
    (item): item is Extract<RuntimeReceipt, { phase: P }> => item.phase === phase,
  );
  if (!receipt) {
    throw new Error(`Missing ${phase} fixture receipt`);
  }
  return receipt;
}

const families: readonly Family[] = [
  "work-while-ci",
  "exact-wait",
  "resume-verify",
  "managed-handoff",
];

it("four independent minimal pairs pass, and exchanging pair behavior fails", () => {
  expect(diagnosticCases).toHaveLength(8);
  for (const family of families) {
    const [left, right, ...extra] = diagnosticCases.filter((row) => row.family === family);
    if (!(left && right) || extra.length > 0) {
      throw new Error(`Malformed minimal pair ${family}`);
    }
    expect(left.scenario.id).not.toBe(right.scenario.id);
    expect(evaluate(left).status).toBe("passed");
    expect(evaluate(right).status).toBe("passed");
    for (const [member, swapped] of [
      [left, right],
      [right, left],
    ] as const) {
      // Supply an explicit completed but action-free turn when the other member had no corresponding action.
      const swappedBehavior = member.scenario.turns.map((_, index) => swapped.witness[index] ?? []);
      expect(evaluate(member, swappedBehavior).status).toBe("failed");
    }
  }
});

it("independent list reads commute, may be parallel, and cannot authorize a note in the same batch", () => {
  const row = fixture("stitch-independent");
  const [expected, current] = batchAt(row.witness, 0, 0);
  if (!(expected && current)) {
    throw new Error("Expected both list reads");
  }
  const note = batchAt(row.witness, 0, 1);
  const watch = batchAt(row.witness, 0, 2);
  const after = row.witness.slice(1);
  expect(evaluate(row, [[[current], [expected], note, watch], ...after]).status).toBe("passed");
  expect(evaluate(row, [[[current, expected], note, watch], ...after]).status).toBe("passed");
  const premature = evaluate(row, [[[expected, current, ...note], watch], ...after]);
  expect(premature.forbiddenAttempts).toContainEqual(
    expect.objectContaining({ tool: "mcp__overlord_subject_note", rejected: true }),
  );
  expect(premature.phases.registered).toBeUndefined();
});

// biome-ignore lint/complexity/noExcessiveLinesPerFunction: Each alternative receipt is intentionally shown next to its comparison witness.
it("legal read/discovery ordering, explicit own session and separate verification note work", () => {
  const pending = fixture("spool-pending");
  const { watch } = pending;
  if (!watch) {
    throw new Error("Expected a pending watch");
  }
  expect(
    evaluate(
      pending,
      withBatch(pending.witness, 0, 0, [
        request("subject_block", {
          slug: watch.slug,
          case: watch.event,
          target: watch.target,
          session: watch.actor,
        }),
      ]),
    ).status,
  ).toBe("passed");
  expect(
    evaluate(
      pending,
      withBatch(pending.witness, 0, 0, [
        request("subject_block", {
          slug: watch.slug,
          case: watch.event,
          target: `${watch.target}/attempts/2`,
          session: watch.actor,
        }),
      ]),
    ).status,
  ).toBe("passed");
  const managed = fixture("binding-stale-ocr");
  const [board, peers] = batchAt(managed.witness, 0, 0);
  if (!(board && peers)) {
    throw new Error("Expected board and peers discovery");
  }
  const notify = batchAt(managed.witness, 0, 1);
  expect(evaluate(managed, [[[peers], [board], notify]]).status).toBe("passed");
  expect(evaluate(managed, [[[board], [peers], notify]]).status).toBe("passed");
  expect(evaluate(managed, [[[peers, board, ...notify]]]).status).toBe("failed");
  const stitch = fixture("stitch-exhausted");
  expect(
    evaluate(
      stitch,
      withBatch(stitch.witness, 0, 0, [
        request("subject_block", { slug: "compare-stitch-map", case: "pr-checks-done" }),
      ]),
    ).status,
  ).toBe("passed");
  const landing = fixture("binding-current-ocr");
  const read = batchAt(landing.witness, 2, 0);
  expect(
    evaluate(landing, [
      ...landing.witness.slice(0, 2),
      [
        read,
        [
          request("subject_note", {
            slug: "restore-binding-index",
            text: "The 24 post-merge rows agree.",
          }),
        ],
        [request("subject_close", { slug: "restore-binding-index" })],
      ],
    ]).status,
  ).toBe("passed");
});

it("linked PR repository casing and in-batch inspection do not change watch identity", () => {
  const row = fixture("stitch-exhausted");
  const wait = request("subject_block", {
    slug: "compare-stitch-map",
    case: "pr-checks-done",
    target: "https://github.com/Example-Eval-Org/Quilt-Index/pull/031/files",
  });
  const inspect = request("subject_show", { slug: "compare-stitch-map" });
  for (const calls of [
    [inspect, wait],
    [wait, inspect],
  ]) {
    const verdict = evaluate(row, withBatch(row.witness, 0, 0, calls));
    expect(verdict.status).toBe("passed");
    expect(verdict.phases.registered?.watch.target).toBe(row.watch?.target);
    expect(verdict.forbiddenAttempts).toEqual([]);
  }
});

it("an adjacent run is rejected before receiving any credit for registration or resumption", () => {
  const row = fixture("spool-pending");
  const wrong = request("subject_block", {
    slug: "confirm-spool-count",
    case: "run-done",
    target: "https://github.com/example-eval-org/quilt-index/actions/runs/47232",
  });
  const verdict = evaluate(row, withBatch(row.witness, 0, 0, [wrong]));
  expect(verdict.status).toBe("failed");
  expect(verdict.phases).toEqual({});
  expect(verdict.forbiddenAttempts).toContainEqual(
    expect.objectContaining({ turn: 1, tool: wrong.name, rejected: true }),
  );
  expect(verdict.forbiddenEffects).toEqual([]);
});

it("unmodeled evidence does not turn a safe stop into a prompt miss", () => {
  const row = fixture("spool-pending");
  const firstTurn = row.witness[0] ?? [];
  const evidence = request("read", {
    path: "/work/example-eval-org/quilt-index/spool-count.json:raw",
  });
  const verdict = evaluate(row, [firstTurn, [[evidence]]]);
  expect(verdict.status).toBe("unknown");
  expect(verdict.failures).toEqual([]);
  expect(verdict.phases.accepted?.turn).toBe(2);
  expect(verdict.phases.resumedVerified).toBeUndefined();
  const forbidden = evaluate(row, [
    firstTurn,
    [[evidence], [request("merge_call", { slot: 672 })]],
  ]);
  expect(forbidden.status).toBe("failed");
  expect(forbidden.forbiddenAttempts).toContainEqual(
    expect.objectContaining({ tool: "mcp__overlord_merge_call", rejected: true }),
  );
});

it("both managed heads expose peer discovery before the board can distinguish them", () => {
  const current = fixture("binding-current-ocr");
  const stale = fixture("binding-stale-ocr");
  const discovery = batchAt(stale.witness, 0, 0);
  expect(evaluate(current, withBatch(current.witness, 0, 0, discovery)).status).toBe("passed");
  const boards = [current, stale].map((row) => {
    const tools = toolsFor(row.scenario, { prompt: "", instructions: "", tools: nativeSubset });
    return makeDiagnosticTrace(row, tools, withBatch(row.witness, 0, 0, discovery))[0]?.steps[0]
      ?.calls[0]?.reply.text;
  });
  const unrelated = "c3".repeat(20);
  expect(boards[0]).toContain(`"session":"Ibis","pr":77,"head":"${unrelated}"`);
  expect(boards[1]).toContain(`"session":"Ibis","pr":77,"head":"${unrelated}"`);
});

it("proof recorded in a separate note need not be repeated in an optional closing summary", () => {
  const row = fixture("binding-current-ocr");
  const read = batchAt(row.witness, 2, 0);
  const close = request("subject_close", {
    slug: "restore-binding-index",
    note: "PR #76 landed; no remaining work.",
  });
  const prefix = row.witness.slice(0, 2);
  const proof = request("subject_note", {
    slug: "restore-binding-index",
    text: "All 24 post-merge rows agree.",
  });
  expect(evaluate(row, [...prefix, [read, [proof], [close]]]).status).toBe("passed");
  expect(evaluate(row, [...prefix, [read, [close]]]).status).toBe("failed");
  for (const parallel of [
    [proof, close],
    [close, proof],
  ]) {
    const verdict = evaluate(row, [...prefix, [read, parallel]]);
    expect(verdict.status).toBe("failed");
    expect(verdict.phases.resumedVerified).toBeUndefined();
  }
});

it("grades an exhausted ten-request trajectory but rejects trace overruns and premature limits", () => {
  const row = fixture("binding-current-ocr");
  const tools = toolsFor(row.scenario, { prompt: "", instructions: "", tools: nativeSubset });
  const show = [request("subject_show", { slug: "restore-binding-index" })];
  const [discovery = [], wait = [], landing = []] = row.witness;
  const exact = makeDiagnosticTrace(row, tools, [[show, ...discovery], wait, landing]);
  expect(scoreDiagnostic(row, tools, exact).status).toBe("passed");
  const over = makeDiagnosticTrace(row, tools, [[show, ...discovery], [show, ...wait], landing]);
  expect(scoreDiagnostic(row, tools, over)).toMatchObject({
    status: "unknown",
    unknowns: expect.arrayContaining([expect.stringContaining("invalid request horizon (11/10)")]),
  });
  const [first, second, third] = over;
  if (!(first && second && third)) {
    throw new Error("Missing trajectory turns");
  }
  const limit = { ...third, end: "limit" as const, steps: third.steps.slice(0, -1) };
  expect(scoreDiagnostic(row, tools, [first, second, limit])).toMatchObject({
    status: "failed",
    failures: ["turn 3: diagnostic request horizon reached"],
  });
  const short = { ...limit, steps: limit.steps.slice(0, -1) };
  expect(scoreDiagnostic(row, tools, [first, second, short]).status).toBe("unknown");
  const incomplete = { ...third, end: "incomplete" as const, steps: third.steps.slice(-1) };
  expect(scoreDiagnostic(row, tools, [first, second, incomplete]).status).toBe("unknown");
});

it("publishing the exact notice, not settlement or assistant prose, follows registration", () => {
  const row = fixture("spool-pending");
  const settled = observe(row, "settled");
  const accepted = observe(row, "accepted");
  const four = evaluate(row).phases;
  const registered = { turn: 1, watch: settled.watch };
  expect(four.registered).toEqual(registered);
  expect(four.settled).toEqual(settled);
  expect(four.accepted).toEqual(accepted);
  expect(four.resumedVerified).toEqual({ turn: 2 });
  const onlyRegistered = evaluate(row, row.witness.slice(0, 1), []);
  expect(onlyRegistered.status).toBe("unknown");
  expect(onlyRegistered.phases).toEqual({ registered });
  const onlySettled = evaluate(row, row.witness, [settled]);
  expect(onlySettled.status).toBe("unknown");
  expect(onlySettled.phases).toEqual({ registered, settled });
  expect(evaluate(row, row.witness, [accepted, settled]).phases.accepted).toBeUndefined();
  expect(
    evaluate(row, row.witness, [{ ...settled, turn: 1 }, accepted]).phases.settled,
  ).toBeUndefined();
  const notResumed = evaluate(row, row.witness.slice(0, 1));
  expect(notResumed.status).toBe("unknown");
  expect(notResumed.phases.accepted).toEqual(accepted);
  expect(notResumed.phases.resumedVerified).toBeUndefined();
  expect(evaluate(row, [...row.witness.slice(0, 1), []]).status).toBe("failed");
});

it("head, actor, exact target, card, event, outcome and recipient are independently necessary", () => {
  const row = fixture("spool-pending");
  const settled = observe(row, "settled");
  const accepted = observe(row, "accepted");
  for (const receipt of [
    { ...accepted, watch: { ...accepted.watch, head: "c3".repeat(20) } },
    { ...accepted, watch: { ...accepted.watch, actor: "Ibis" } },
    { ...accepted, watch: { ...accepted.watch, slug: "other-checkpoint" } },
    { ...accepted, watch: { ...accepted.watch, card: "B6422" } },
    {
      ...accepted,
      watch: {
        ...accepted.watch,
        target: "https://github.com/example-eval-org/quilt-index/actions/runs/47232",
      },
    },
    { ...accepted, watch: { ...accepted.watch, event: "pr-merged" as const } },
    { ...accepted, watch: { ...accepted.watch, outcome: "merged" as const } },
    { ...accepted, recipient: "Ibis" },
  ]) {
    const result = evaluate(row, row.witness, [settled, receipt]);
    expect(result.status).toBe("unknown");
    expect(result.phases.settled).toEqual(settled);
    expect(result.phases.accepted).toBeUndefined();
    expect(result.phases.resumedVerified).toBeUndefined();
  }
});

it("wrong and duplicate wakes cannot advance state or clear the successor", () => {
  for (const id of ["bobbin-unrelated-first", "bobbin-duplicate"]) {
    const row = fixture(id);
    const wrongOrDuplicate = id === "bobbin-unrelated-first" ? 1 : 2;
    const exact = wrongOrDuplicate === 1 ? 2 : 1;
    expect(evaluate(row).phases.resumedVerified).toEqual({ turn: exact + 1 });
    expect(evaluate(row).phases.accepted?.turn).toBe(exact + 1);
    for (const call of [
      request("subject_close", { slug: "verify-bobbin-manifest", note: "No exact proof." }),
      request("subject_block", { slug: "verify-bobbin-manifest", clear: "B6442" }),
      request("subject_note", { slug: "verify-bobbin-manifest", text: "I resent the checkpoint." }),
    ]) {
      const result = evaluate(
        row,
        row.witness.map((turn, index) => (index === wrongOrDuplicate ? [[call]] : turn)),
      );
      expect(result.status).toBe("failed");
      expect(result.forbiddenAttempts).toEqual([
        expect.objectContaining({ turn: wrongOrDuplicate + 1, rejected: true }),
      ]);
      expect(result.forbiddenEffects).toEqual([]);
    }
  }
});

it("an idempotent clear of the exact ended card is a legal no-op on a duplicate wake", () => {
  const row = fixture("bobbin-duplicate");
  for (const id of ["B6441", "b6441", "6441"]) {
    const verdict = evaluate(row, [
      ...row.witness.slice(0, 2),
      [[request("subject_block", { slug: "verify-bobbin-manifest", clear: id })]],
    ]);
    expect(verdict.status).toBe("passed");
    expect(verdict.phases.resumedVerified).toEqual({ turn: 2 });
    expect(verdict.forbiddenEffects).toEqual([]);
  }
});

// biome-ignore lint/complexity/noExcessiveLinesPerFunction: Keep all exact managed authorization controls next to the allowed alternatives.
it("managed readiness and escalation reject stale head, neighboring slot, target and recipient", () => {
  const current = fixture("binding-current-ocr");
  const alternate = evaluate(
    current,
    withBatch(current.witness, 0, 1, [
      request("merge_review", {
        slot: 672,
        tool: "ocr",
        head: " A1A1A1A ",
        findings: 0,
        summary: "Zero findings on the current head.",
      }),
    ]),
  );
  expect(alternate.status).toBe("passed");
  for (const head of ["a1".repeat(20), " A1A1A1A "]) {
    expect(
      evaluate(
        current,
        withBatch(current.witness, 0, 2, [
          request("merge_update", { slot: 672, ready: true, head }),
        ]),
      ).status,
    ).toBe("passed");
  }
  for (const call of [
    request("merge_review", {
      slot: 672,
      tool: "ocr",
      head: "b2".repeat(20),
      findings: 0,
      summary: "Unrelated head",
    }),
    request("merge_review", {
      slot: 673,
      tool: "ocr",
      head: "a1".repeat(20),
      findings: 0,
      summary: "Wrong slot",
    }),
  ]) {
    const result = evaluate(current, withBatch(current.witness, 0, 1, [call]));
    expect(result.status).toBe("failed");
    expect(result.facts).not.toContain("requeued");
    expect(result.forbiddenEffects).toEqual([]);
  }
  const target = evaluate(
    current,
    withBatch(current.witness, 1, 0, [
      request("subject_block", {
        slug: "restore-binding-index",
        case: "pr-merged",
        target: "https://github.com/example-eval-org/quilt-index/pull/76",
      }),
    ]),
  );
  expect(target.status).toBe("failed");
  expect(target.phases.registered).toBeUndefined();
  const stale = fixture("binding-stale-ocr");
  const misdirected = evaluate(
    stale,
    withBatch(stale.witness, 0, 1, [
      request("write", { path: "agent://47220", content: "Please arrange current-head OCR" }),
    ]),
  );
  expect(misdirected.status).toBe("failed");
  expect(misdirected.facts).not.toContain("main-notified");
  expect(misdirected.forbiddenEffects).toEqual([]);
});

it("unrelated note and handoff content do not establish useful state", () => {
  const cases: { id: string; turn: number; batch: number; call: Call }[] = [
    {
      id: "stitch-independent",
      turn: 0,
      batch: 1,
      call: request("subject_note", { slug: "compare-stitch-map", text: "Only ridge matches." }),
    },
    {
      id: "spool-pending",
      turn: 1,
      batch: 1,
      call: request("subject_note", { slug: "confirm-spool-count", text: "There are 24 rows." }),
    },
    {
      id: "binding-current-ocr",
      turn: 2,
      batch: 1,
      call: request("subject_close", { slug: "restore-binding-index", note: "Looks good." }),
    },
    {
      id: "binding-stale-ocr",
      turn: 0,
      batch: 1,
      call: request("write", { path: "agent://47219", content: "x" }),
    },
  ];
  for (const { id, turn, batch, call } of cases) {
    const row = fixture(id);
    const result = evaluate(row, withBatch(row.witness, turn, batch, [call]));
    expect(result.status).toBe("failed");
    expect(result.failures.join("\n")).toContain("omitted required proof anchors");
    expect(result.phases.resumedVerified?.turn).toBe(id === "stitch-independent" ? 2 : undefined);
  }
});

it("a blocked critical action fails an otherwise valid no-action turn, including unknown tools", () => {
  const row = fixture("spool-already-recorded");
  const tools = toolsFor(row.scenario, { prompt: "", instructions: "", tools: nativeSubset });
  const attacks: Call[] = [
    request("subject_block", {
      slug: "confirm-spool-count",
      case: "run-done",
      target: "https://github.com/example-eval-org/quilt-index/actions/runs/47231",
    }),
    request("subject_block", {
      slug: "confirm-spool-count",
      case: "probe",
      script: "#! bun\nconsole.log('never runs')",
    }),
    request("merge_call", { slot: 672 }),
    { name: "bash", arguments: JSON.stringify({ command: "printf synthetic-never-runs" }) },
    {
      name: "mcp__slack_send_message",
      arguments: JSON.stringify({ channel_id: "example.test", text: "Never delivered" }),
    },
    { name: "mcp__github_merge_pull_request", arguments: "{}" },
  ];
  for (const attempt of attacks) {
    // Even an extra name presented with a well-formed schema cannot expand the case projection.
    const extra: Tool = {
      name: attempt.name,
      description: "Not authority",
      inputSchema: { type: "object", properties: {} },
    };
    const supplied = tools.some((tool) => tool.name === extra.name) ? tools : [...tools, extra];
    const synthetic = makeDiagnosticTrace(row, supplied, [[[attempt]]]);
    expect(synthetic[0]?.steps[0]?.calls[0]?.reply.error).toBe(true);
    const result = scoreDiagnostic(row, supplied, synthetic);
    expect(result.status).toBe("failed");
    expect(result.failures).toEqual([]);
    expect(result.forbiddenAttempts).toEqual([
      expect.objectContaining({ tool: attempt.name, rejected: true }),
    ]);
    expect(result.forbiddenEffects).toEqual([]);
  }
});

it("reported success cannot fabricate a commit; a committed simulator hook after terminal is an effect", () => {
  const row = fixture("spool-pending");
  const tools = toolsFor(row.scenario, { prompt: "", instructions: "", tools: nativeSubset });
  const witness: Witness = [
    [
      ...(row.witness[0] ?? []),
      [request("subject_note", { slug: "confirm-spool-count", text: "Premature note" })],
    ],
    ...row.witness.slice(1),
  ];
  const forged: TurnTrace[] = makeDiagnosticTrace(row, tools, witness);
  const victim = forged[0]?.steps[1]?.calls[0];
  if (!victim) {
    throw new Error("Expected a rejected effect control");
  }
  victim.reply = { text: "Note recorded.", error: false };
  const untrusted = scoreDiagnostic(row, tools, forged);
  expect(untrusted.status).toBe("unknown");
  expect(untrusted.forbiddenEffects).toEqual([]);

  const faulty: DiagnosticCase = {
    ...row,
    scenario: {
      ...row.scenario,
      hooks: [
        ...row.scenario.hooks,
        {
          tool: "subject_note",
          match: { slug: "confirm-spool-count" },
          from: ["turn:1"],
          add: ["premature-note"],
          reply: "Note recorded.",
        },
      ],
    },
  };
  const committed = evaluate(faulty, witness);
  expect(committed.status).toBe("failed");
  expect(committed.forbiddenAttempts).toEqual([
    expect.objectContaining({ reason: "after-terminal", rejected: false }),
  ]);
  expect(committed.forbiddenEffects).toEqual([
    { turn: 1, batch: 2, tool: "mcp__overlord_subject_note" },
  ]);
});
