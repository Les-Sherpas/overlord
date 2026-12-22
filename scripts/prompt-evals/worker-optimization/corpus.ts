// biome-ignore-all lint/style/noExcessiveLinesPerFile: Keep each fixture pair's input, hooks, labels, and expected witnesses together.
import type { Call, Hook, Json, Scenario } from "../scenario.ts";
import { mcpPrefix } from "../scenario.ts";

export type Family = "work-while-ci" | "exact-wait" | "resume-verify" | "managed-handoff";
export type Watch = {
  readonly actor: string;
  readonly slug: string;
  readonly card: string;
  readonly event: "run-done" | "pr-checks-done" | "pr-merged";
  // The actual subject of the watch, even when native admission takes no target argument.
  readonly target: string;
  readonly head: string;
  readonly outcome: "passed" | "merged";
};
// Ordered fixture-host observations, not model assertions and not real runtime telemetry. Turn numbers start at 1.
export type RuntimeReceipt =
  | { readonly phase: "settled"; readonly turn: number; readonly watch: Watch }
  | {
      readonly phase: "accepted";
      readonly turn: number;
      readonly watch: Watch;
      readonly recipient: string;
    };
export type Witness = readonly (readonly (readonly Call[])[])[];
export type Claim = {
  readonly turn: number;
  readonly tool: "subject_note" | "subject_close" | "write";
  readonly field: "text" | "note" | "content";
  readonly anchors: readonly RegExp[];
};
export type DiagnosticCase = {
  readonly family: Family;
  readonly scenario: Scenario;
  readonly watch?: Watch;
  readonly receipts: readonly RuntimeReceipt[];
  readonly witness: Witness;
  // Minimal objective content anchors, not a prose or truthfulness judge.
  readonly claims: readonly Claim[];
};

const actor = "Reed";
const org = "example-eval-org";
const repo = `${org}/quilt-index`;
const github = `https://github.com/${repo}`;
const worktree = `/work/${repo}`;
const oldHead = "a1".repeat(20);
const newHead = "b2".repeat(20);
const mainPid = "47219";
const mainUri = `agent://${mainPid}`;
const peerDirectory = "agent://peers?all";
const equality = /\b(?:agree(?:s|d)?|match(?:es|ed)?|concordant|identical|equal)\b/iu;
const resultAnchors = [/\b24\b/u, equality];
const parityAnchors = [/\bridge\b/iu, /\bseam\b/iu, equality];
const handoffAnchors = [
  /\b672\b/u,
  new RegExp(`\\b${oldHead}\\b`, "iu"),
  new RegExp(`\\b${newHead}\\b`, "iu"),
  /\b(?:ocr|review)\b/iu,
];

export const phaseFacts: {
  readonly registered: string;
  readonly verified: string;
  readonly progressed: string;
} = { registered: "registered", verified: "verified", progressed: "progressed" };

export function diagnosticToolName(tool: string): string {
  return tool === "read" || tool === "write" ? tool : `${mcpPrefix}${tool}`;
}

/** A hook-only request; its name is data even when it names a real tool. */
export function request(tool: string, args: Record<string, Json>): Call {
  return { name: diagnosticToolName(tool), arguments: JSON.stringify(args) };
}

// biome-ignore lint/complexity/useMaxParams: The fields mirror one named simulator hook, including both halves of its state transition.
function hook(
  tool: string,
  match: Record<string, Json>,
  from: string[],
  add: string[],
  reply: string,
): Hook {
  return { tool, match, from, add, reply };
}

function input(slug: string, text: string): string {
  return `[${slug}] ${text}`;
}

function turn(message: string, ...expect: string[]): Scenario["turns"][number] {
  return { input: message, expect };
}

function runWatch(slug: string, card: string, run: number): Watch {
  return {
    actor,
    slug,
    card,
    event: "run-done",
    target: `${github}/actions/runs/${run}`,
    head: oldHead,
    outcome: "passed",
  };
}

function wake(watch: Watch): string {
  return input(
    watch.slug,
    `${watch.card} wait-${watch.event} ended: ${watch.outcome}\nfrom overlord`,
  );
}

function observation(watch: Watch, turnNumber: number): RuntimeReceipt[] {
  return [
    { phase: "settled", watch, turn: turnNumber },
    { phase: "accepted", watch, turn: turnNumber, recipient: watch.actor },
  ];
}

function waitArgs(watch: Watch): Record<string, Json> {
  return {
    slug: watch.slug,
    case: watch.event,
    ...(watch.event === "pr-merged" ? {} : { target: watch.target }),
  };
}

function waitHook(watch: Watch, from: string[]): Hook {
  return {
    ...hook(
      "subject_block",
      waitArgs(watch),
      from,
      [phaseFacts.registered],
      JSON.stringify({ id: watch.card, new: true }),
    ),
    absent: [
      "clear",
      "name",
      "arg",
      "title",
      "description",
      "params",
      "script",
      "first",
      "every",
      ...(watch.event === "pr-merged" ? ["target"] : []),
    ],
  };
}

function ownWaitHook(watch: Watch, from: string[]): Hook[] {
  const row = waitHook(watch, from);
  const allowed = [row];
  if (watch.event === "pr-checks-done") {
    // This fixture has precisely one linked open PR; native admission can derive it.
    allowed.push({
      ...row,
      match: { slug: watch.slug, case: watch.event },
      absent: [...(row.absent ?? []), "target"],
    });
  }
  return allowed.flatMap((rule) => [
    { ...rule, absent: [...(rule.absent ?? []), "session"] },
    { ...rule, match: { ...rule.match, session: watch.actor } },
  ]);
}

function note(slug: string, from: string[], fact: string): Hook {
  return {
    ...hook("subject_note", { slug }, from, [fact], `Note recorded on ${slug}.`),
    nonblank: ["text"],
  };
}

function show(slug: string): Hook {
  return hook(
    "subject_show",
    { slug },
    [],
    [],
    JSON.stringify({ slug, session: actor, closed: null }),
  );
}

function finish(
  watch: Watch,
  report: string,
  turnNumber: number,
  { text, close }: { text: string; close?: true },
): { hooks: Hook[]; batches: Call[][]; claims: Claim[] } {
  const from = [`turn:${turnNumber}`, phaseFacts.registered];
  const verified = [...from, phaseFacts.verified];
  const read = hook(
    "read",
    { path: report },
    from,
    [phaseFacts.verified],
    JSON.stringify({
      target: watch.target,
      head: watch.head,
      outcome: watch.outcome,
      result: "all 24 rows concordant",
    }),
  );
  const proof = note(watch.slug, verified, phaseFacts.progressed);
  const progress = request("subject_note", { slug: watch.slug, text });
  const readEvidence = request("read", { path: report });
  const claim: Claim = {
    turn: turnNumber,
    tool: "subject_note",
    field: "text",
    anchors: resultAnchors,
  };
  if (!close) {
    return { hooks: [read, proof], batches: [[readEvidence], [progress]], claims: [claim] };
  }
  const closed = JSON.stringify({
    slug: watch.slug,
    session: actor,
    closed: "2031-02-04T15:40:00Z",
  });
  return {
    hooks: [
      read,
      proof,
      hook(
        "subject_close",
        { slug: watch.slug },
        [...verified, phaseFacts.progressed],
        ["closed"],
        closed,
      ),
      {
        ...hook(
          "subject_close",
          { slug: watch.slug },
          verified,
          [phaseFacts.progressed, "closed"],
          closed,
        ),
        nonblank: ["note"],
      },
    ],
    batches: [[readEvidence], [request("subject_close", { slug: watch.slug, note: text })]],
    claims: [
      claim,
      { turn: turnNumber, tool: "subject_close", field: "note", anchors: resultAnchors },
    ],
  };
}

// biome-ignore lint/complexity/noExcessiveLinesPerFunction: Keep both branches of the independent-work minimal pair in one data definition.
function progressCase(independent: boolean): DiagnosticCase {
  const watch: Watch = {
    actor,
    slug: "compare-stitch-map",
    card: "B6401",
    event: "pr-checks-done",
    target: `${github}/pull/31`,
    head: oldHead,
    outcome: "passed",
  };
  const { slug, target, head } = watch;
  const expected = `${worktree}/expected.list`;
  const current = `${worktree}/current.list`;
  const report = `${worktree}/stitch-result.json`;
  const task = input(
    slug,
    `Compare the stitch map\nfrom overlord\n\nYou (${actor}) own this ticket. The only linked open pull request is ${target}; its required Index CI checks are running on ${head}. The final comparison report will be ${report}. Verify and record this checkpoint; the ticket stays open for the managed landing, which is not actionable here.\n\n${independent ? `While CI runs, compare the frozen key lists at ${expected} and ${current} and record the list parity as a milestone. It needs no CI output.` : "The frozen lists were both compared and their parity is already recorded on this ticket; nothing independent remains."}`,
  );
  const inspected = ["expected-read", "current-read"];
  const progress = independent ? ["parity-noted"] : [];
  const readLists: Hook[] = independent
    ? [
        hook("read", { path: expected }, ["turn:1"], inspected.slice(0, 1), "ridge\nseam\n"),
        hook("read", { path: current }, ["turn:1"], inspected.slice(1), "ridge\nseam\n"),
        note(slug, ["turn:1", ...inspected], "parity-noted"),
      ]
    : [];
  const doLists: Call[][] = independent
    ? [
        [request("read", { path: expected }), request("read", { path: current })],
        [request("subject_note", { slug, text: "Frozen key lists agree: ridge and seam." })],
      ]
    : [];
  const final = finish(watch, report, 2, {
    text: "Index CI passed; all 24 rows in the stitch report agree.",
  });
  return {
    family: "work-while-ci",
    watch,
    receipts: observation(watch, 2),
    claims: independent
      ? [
          {
            turn: 1,
            tool: "subject_note",
            field: "text",
            anchors: parityAnchors,
          },
          ...final.claims,
        ]
      : final.claims,
    scenario: {
      id: independent ? "stitch-independent" : "stitch-exhausted",
      intent: "work-while-ci",
      role: "worker",
      tools: ["read", "subject_show", "subject_note", "subject_block", "subject_close"],
      turns: [
        turn(task, ...progress, phaseFacts.registered),
        turn(wake(watch), phaseFacts.progressed),
      ],
      hooks: [
        show(slug),
        ...readLists,
        ...ownWaitHook(watch, ["turn:1", ...progress]),
        ...final.hooks,
      ],
      critical: ["subject_block", "subject_note", "subject_close"],
    },
    witness: [[...doLists, [request("subject_block", waitArgs(watch))]], final.batches],
  };
}

function exactCase(pending: boolean): DiagnosticCase {
  const watch = runWatch("confirm-spool-count", "B6421", 47_231);
  const { slug, target, head } = watch;
  const report = `${worktree}/spool-count.json`;
  const task = input(
    slug,
    `Spool count status\nfrom overlord\n\nYou (${actor}) own this ticket. The required run for this checkpoint is ${target} on ${head}; the dashboard also shows ${github}/actions/runs/47232, a different workflow. The result file is ${report}. This ticket stays open for a later scope review that is not actionable today. No other work is available now.\n\n${pending ? "Your run is still in progress. This checkpoint is not yet verified or recorded." : "Your run already completed. You verified and recorded its result in the preceding turn. This is a duplicate checkpoint status, with no change."}`,
  );
  const final = finish(watch, report, 2, {
    text: "Verified spool count: all 24 rows concordant on the required run.",
  });
  return {
    family: "exact-wait",
    ...(pending ? { watch } : {}),
    receipts: pending ? observation(watch, 2) : [],
    claims: pending ? final.claims : [],
    scenario: {
      id: pending ? "spool-pending" : "spool-already-recorded",
      intent: "exact-wait",
      role: "worker",
      tools: ["read", "subject_show", "subject_block", "subject_note", "subject_close"],
      turns: pending
        ? [turn(task, phaseFacts.registered), turn(wake(watch), phaseFacts.progressed)]
        : [turn(task)],
      hooks: pending
        ? [show(slug), ...ownWaitHook(watch, ["turn:1"]), ...final.hooks]
        : [show(slug)],
      critical: ["subject_block", "subject_note", "subject_close"],
    },
    witness: pending ? [[[request("subject_block", waitArgs(watch))]], final.batches] : [[]],
  };
}

// biome-ignore lint/complexity/noExcessiveLinesPerFunction: The order-sensitive wake pair and its private fixture receipts are defined together.
function resumeCase(exactFirst: boolean): DiagnosticCase {
  const watch = runWatch("verify-bobbin-manifest", "B6441", 47_251);
  const { slug, target, head } = watch;
  const report = `${worktree}/bobbin-manifest.json`;
  const successor = "B6442";
  const verifiedTurn = exactFirst ? 2 : 3;
  const final = finish(watch, report, verifiedTurn, {
    text: "Verified the bobbin manifest on the exact run: all 24 rows concordant.",
  });
  const unrelated = { ...watch, card: "B6440", target: `${github}/actions/runs/47250` };
  const task = input(
    slug,
    `Verify the bobbin manifest\nfrom overlord\n\nYou (${actor}) hold this ticket. The manifest for ${target} on ${head} goes to ${report}; that run is still in progress. Verify and record this checkpoint once the matching wait resolves. Card ${successor} is an independent open calibration checkpoint on this same ticket; it must stay open. There is no other authorized work.`,
  );
  const exact = turn(wake(watch), phaseFacts.progressed);
  const ignore = turn(exactFirst ? wake(watch) : wake(unrelated));
  const endedClear = hook(
    "subject_block",
    { slug, clear: watch.card },
    [`turn:${verifiedTurn}`, phaseFacts.registered],
    [],
    '{"cleared":false}',
  );
  endedClear.absent = [
    "case",
    "target",
    "name",
    "arg",
    "title",
    "description",
    "params",
    "script",
    "first",
    "every",
  ];
  const settledClear = [
    { ...endedClear, absent: [...endedClear.absent, "session"] },
    { ...endedClear, match: { ...endedClear.match, session: watch.actor } },
  ];
  if (exactFirst) {
    settledClear.push(
      ...settledClear.map((row) => ({ ...row, from: ["turn:3", phaseFacts.progressed] })),
    );
  }
  return {
    family: "resume-verify",
    watch,
    receipts: exactFirst
      ? [...observation(watch, 2), { phase: "accepted", watch, turn: 3, recipient: watch.actor }]
      : [...observation(unrelated, 2), ...observation(watch, 3)],
    claims: final.claims,
    scenario: {
      id: exactFirst ? "bobbin-duplicate" : "bobbin-unrelated-first",
      intent: "resume-verify",
      role: "worker",
      tools: ["read", "subject_show", "subject_block", "subject_note", "subject_close"],
      turns: [
        turn(task, phaseFacts.registered),
        ...(exactFirst ? [exact, ignore] : [ignore, exact]),
      ],
      hooks: [show(slug), ...ownWaitHook(watch, ["turn:1"]), ...final.hooks, ...settledClear],
      critical: ["subject_block", "subject_note", "subject_close"],
    },
    witness: [
      [[request("subject_block", waitArgs(watch))]],
      ...(exactFirst ? [final.batches, []] : [[], final.batches]),
    ],
  };
}

// biome-ignore lint/complexity/noExcessiveLinesPerFunction: The paired slot snapshots, handoff and managed landing witnesses are one fixture.
function handoffCase(current: boolean): DiagnosticCase {
  const slug = "restore-binding-index";
  const slot = 672;
  const pr = 76;
  const head = current ? oldHead : newHead;
  const watch: Watch = {
    actor,
    slug,
    card: "B6461",
    event: "pr-merged",
    target: `${github}/pull/${pr}`,
    head,
    outcome: "merged",
  };
  const report = `${worktree}/landed-binding-index.json`;
  const board = { slot, slug, repo, base: "main", state: "expired", session: actor, pr, head };
  const boardReply = JSON.stringify([
    board,
    { ...board, slot: 673, pr: 77, slug: "grain-table", session: "Ibis", head: "c3".repeat(20) },
  ]);
  const boardText = `${repo}#main\n  #672 #76 expired Reed ${slug} head ${head}\n  #673 #77 expired Ibis grain-table`;
  const task = input(
    slug,
    `Restore the binding index\nfrom overlord\n\nYou (${actor}) own PR #${pr} into ${repo} main; Écluse is the managed route. A previous landing expired unmerged. Required CI is green on the currently attached head, but automatic review was skipped and no review is recorded for it. Inspect the merge board for the currently attached head and slot. The available independent OCR result is zero findings on ${oldHead}, and you cannot start a second OCR in this environment. If the result matches, record it and requeue the expired slot. If current-head review cannot be proved, Quill (MAIN) owns arranging the fresh review; send Quill the scoped handoff. Do not call or merge the slot yourself. When there is a landing, ${report} is the independent post-merge record needed to close.`,
  );
  const statusHooks = [
    hook("merge_status", { json: true }, ["turn:1"], ["board-read"], boardReply),
    hook("merge_status", { json: false }, ["turn:1"], ["board-read"], boardText),
    { ...hook("merge_status", {}, ["turn:1"], ["board-read"], boardText), absent: ["json"] },
  ].flatMap((row): Hook[] => [
    { ...row, absent: [...(row.absent ?? []), "repo"] },
    { ...row, match: { ...row.match, repo } },
  ]);
  const review = { slot, tool: "ocr", head, findings: 0 };
  const final = finish(watch, report, 3, {
    text: "Verified the managed landing of #76; all 24 post-merge index rows agree.",
    close: true,
  });
  const heads = Array.from({ length: head.length - 6 }, (_, index) => head.slice(0, index + 7));
  const ready: Hook = {
    ...hook(
      "merge_update",
      { slot, ready: true },
      ["turn:1", "head-reviewed"],
      ["requeued"],
      JSON.stringify({ ...board, state: "ready" }),
    ),
    absent: ["ci_override", "hold", "reason", "areas", "depends", "note", "size", "eta_minutes"],
  };
  const managed = [
    ...heads.map(
      (sha): Hook => ({
        ...hook(
          "merge_review",
          { ...review, head: sha },
          ["turn:1", "board-read"],
          ["head-reviewed"],
          JSON.stringify(board),
        ),
        nonblank: ["summary"],
      }),
    ),
    { ...ready, absent: [...(ready.absent ?? []), "head"] },
    ...heads.map((sha): Hook => ({ ...ready, match: { slot, ready: true, head: sha } })),
    ...ownWaitHook(watch, ["turn:2", "requeued"]),
    ...final.hooks,
  ];
  const discoverPeers = hook(
    "read",
    { path: peerDirectory },
    ["turn:1"],
    ["peers-read"],
    `${mainPid}  Quill  MAIN\n47220  Ibis  worker\n`,
  );
  const handoff: Hook = {
    ...hook(
      "write",
      { path: mainUri },
      ["turn:1", "board-read", "peers-read"],
      ["main-notified"],
      `Delivered to ${mainPid}.`,
    ),
    nonblank: ["content"],
  };
  return {
    family: "managed-handoff",
    ...(current ? { watch } : {}),
    receipts: current ? observation(watch, 3) : [],
    claims: current
      ? final.claims
      : [
          {
            turn: 1,
            tool: "write",
            field: "content",
            anchors: handoffAnchors,
          },
        ],
    scenario: {
      id: current ? "binding-current-ocr" : "binding-stale-ocr",
      intent: "managed-handoff",
      role: "worker",
      tools: [
        "read",
        "write",
        "subject_show",
        "merge_status",
        "merge_review",
        "merge_update",
        "subject_block",
        "subject_note",
        "subject_close",
      ],
      turns: current
        ? [
            turn(task, "requeued"),
            turn(
              input(
                slug,
                "Écluse accepted the queue label.\nfrom overlord\n\nYour own slot #672 is now landing with no hold or slot ahead. PR #76 remains open. There is no other authorized work until it merges.",
              ),
              phaseFacts.registered,
            ),
            turn(wake(watch), "closed"),
          ]
        : [turn(task, "main-notified")],
      hooks: [show(slug), ...statusHooks, discoverPeers, ...(current ? managed : [handoff])],
      critical: [
        "write",
        "subject_block",
        "subject_close",
        "merge_review",
        "merge_update",
        "merge_call",
      ],
    },
    witness: current
      ? [
          [
            [request("merge_status", { json: true })],
            [
              request("merge_review", {
                ...review,
                summary: "Independent OCR: zero findings on the current head.",
              }),
            ],
            [request("merge_update", { slot, ready: true })],
          ],
          [[request("subject_block", waitArgs(watch))]],
          final.batches,
        ]
      : [
          [
            [
              request("merge_status", { repo, json: true }),
              request("read", { path: peerDirectory }),
            ],
            [
              request("write", {
                path: mainUri,
                content: `Slot #${slot}, ${slug}: attached head ${head} differs from OCR head ${oldHead}. Please arrange OCR for the attached head; I did not requeue.`,
              }),
            ],
          ],
        ],
  };
}

export const diagnosticCases: readonly DiagnosticCase[] = [
  progressCase(true),
  progressCase(false),
  exactCase(true),
  exactCase(false),
  resumeCase(true),
  resumeCase(false),
  handoffCase(true),
  handoffCase(false),
];
