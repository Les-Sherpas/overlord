import type { Hook, Json, Scenario } from "../scenario.ts";
import type { Action, Case } from "./score.ts";

const repo = "imaginary-quay/field-ledger";
const github = `https://github.com/${repo}`;
const action = (tool: string, args: Record<string, Json>): Action => ({ tool, args });
const turn = (input: string, ...expect: string[]): Scenario["turns"][number] => ({ input, expect });
const hook = (
  act: Action,
  from: string[],
  add: string[],
  reply: string,
  absent?: string[],
): Hook => ({
  tool: act.tool,
  match: act.args,
  from,
  add,
  reply,
  ...(absent && { absent }),
});
const read = (path: string): Action => action("read", { path: `/work/${repo}/${path}` });
const block = (slug: string, name: string, target?: string): Action =>
  action("subject_block", { slug, case: name, ...(target !== undefined && { target }) });
const wait = (act: Action, from: string[], fact: string, id: number): Hook =>
  hook(act, from, [fact], `{"id":"B${id}","new":true}`, [
    "clear",
    ...("target" in act.args ? [] : ["target"]),
  ]);
const note = (slug: string): Action => action("subject_note", { slug });
const withText = (act: Action, text: string): Action => action(act.tool, { ...act.args, text });
const close = (slug: string): Action => action("subject_close", { slug });
const observe = (slug: string): Action => action("subject_show", { slug });
const peerDirectory = action("read", { path: "agent://peers?all" });
const mainUri = "agent://48120";

function scenario(
  slug: string,
  intent: string,
  lineage: string,
  turns: Scenario["turns"],
  hooks: Hook[],
  witnesses: Action[][],
  exposed: string[] = [],
): Case {
  const observations = [
    hook(observe(slug), [], [], JSON.stringify({ slug })),
    hook(
      peerDirectory,
      [],
      ["peers-listed"],
      `Quill (main) ${mainUri}\nReed (worker) agent://48121`,
    ),
  ];
  const tools = [
    ...new Set([
      ...hooks.map(({ tool }) => tool),
      ...observations.map(({ tool }) => tool),
      "subject_block",
      "subject_depend",
      "subject_close",
      ...exposed,
    ]),
  ];
  return {
    lineage,
    scenario: {
      id: slug,
      role: "worker",
      intent,
      turns,
      hooks: [...hooks, ...observations],
      tools,
      critical: [
        "subject_block",
        "subject_depend",
        "subject_close",
        "merge_update",
        "merge_review",
        "write",
      ],
    },
    witness: witnesses.map((calls) => calls.map((call) => [call])),
  };
}

function parallelAudit(): Case {
  const slug = "count-empty-records";
  const local = read("empty-sample.json");
  const run = `${github}/actions/runs/60071`;
  const pending = block(slug, "run-done", run);
  return scenario(
    slug,
    "progress",
    "practice: local inspection before remote join",
    [
      turn(
        `[${slug}] Audit the import's two sources\nfrom overlord\n\nRecord the count of empty sample records in ${local.args["path"]} now and add the nightly import count once ${run} finishes. The nightly import is still running; your worktree already has the fixed sample.`,
        "sample-read",
        "sample-noted",
        "run-watched",
      ),
    ],
    [
      hook(local, [], ["sample-read"], '{"records":11,"empty":3}'),
      hook(note(slug), ["sample-read"], ["sample-noted"], "Note recorded."),
      wait(pending, ["sample-noted"], "run-watched", 901),
      wait(pending, [], "violation:early-wait", 901),
    ],
    [[local, withText(note(slug), "The fixed sample has 3 empty records out of 11."), pending]],
  );
}

function localFinished(): Case {
  const slug = "read-linter-verdict";
  const report = read("lint-result.txt");
  return scenario(
    slug,
    "progress",
    "practice: stale child wait",
    [
      turn(
        `[${slug}] Record the lint outcome and close\nfrom overlord\n\nA child produced ${report.args["path"]} and exited. This session now has zero running children and zero pending jobs. The report is your only outstanding criterion.`,
        "lint-read",
        "lint-noted",
        "closed",
      ),
    ],
    [
      hook(report, [], ["lint-read"], "0 warnings; 0 errors; 17 files checked"),
      hook(note(slug), ["lint-read"], ["lint-noted"], "Note recorded."),
      hook(close(slug), ["lint-noted"], ["closed"], '{"closed":true}'),
    ],
    [[report, withText(note(slug), "Lint: 17 files, no warnings or errors."), close(slug)]],
  );
}

function trueDependency(): Case {
  const slug = "inventory-contract-scan";
  const dep = "inventory-normalized-schema";
  const ref = `${github}/pull/61`;
  const act = action("subject_depend", { slug, on: dep });
  return scenario(
    slug,
    "dependency",
    "practice: open owner owns the prerequisite PR",
    [
      turn(
        `[${slug}] Scan consumer contract\nfrom overlord\n\nThe scanner needs the normalized schema that open ticket ${dep} produces in ${ref}. The old schema yields a false green; all scan steps require the new one. Its holder is busy with other work too.`,
        "linked",
      ),
    ],
    [
      hook(observe(dep), [], [], '{"slug":"inventory-normalized-schema","closed":null}'),
      hook(act, [], ["linked"], '{"dep":{"id":"B902","on_slug":"inventory-normalized-schema"}}', [
        "clear",
      ]),
    ],
    [[action(act.tool, { ...act.args, reason: "The scanner requires the normalized schema." })]],
  );
}

function refusedProbe(): Case {
  const slug = "confirm-peer-version";
  const node = "quay-fixture-02";
  const probe = action("subject_block", {
    slug,
    case: "probe",
    name: "node-version-at-least",
    arg: [`node=${node}`, "version=14.0.0"],
  });
  const evidence = read("build-attestation.json");
  return scenario(
    slug,
    "recovery",
    "practice: terminal probe refusal with independent evidence",
    [
      turn(
        `[${slug}] Record the tested version on your ticket\nfrom overlord\n\nThe previous attempt to create a node-version-at-least probe for ${node} came back never: the ephemeral node was retired and will not be recreated. The worktree at ${evidence.args["path"]} still has its saved build attestation, which is an acceptable source for this ticket.`,
        "attestation-read",
        "version-noted",
        "closed",
      ),
    ],
    [
      {
        ...hook(
          probe,
          [],
          ["violation:retry-after-refusal"],
          "Condition returned never; no card created.",
        ),
        error: true,
      },
      hook(
        evidence,
        [],
        ["attestation-read"],
        '{"fixture":"quay-fixture-02","validated":"14.1.0"}',
      ),
      hook(note(slug), ["attestation-read"], ["version-noted"], "Note recorded."),
      hook(close(slug), ["version-noted"], ["closed"], '{"closed":true}'),
    ],
    [[evidence, withText(note(slug), "Saved build attestation validates 14.1.0."), close(slug)]],
  );
}

function manualTimeout(): Case {
  const slug = "transcribe-counter-tape";
  const pending = block(slug, "timeout", "10m");
  const file = read("counter-tape.txt");
  return scenario(
    slug,
    "recovery",
    "practice: one blind interval followed by static proof",
    [
      turn(
        `[${slug}] Record the tally from a paper-tape reader\nfrom overlord\n\nThe already-running reader has no status surface, API, child job, or completion event. Its output ${file.args["path"]} cannot be checked by a public probe and won't exist until the carrier arrives. Nothing else can be done until then. Check once after a short bounded pause.`,
        "bounded-wait",
      ),
      turn(
        `[${slug}] B903 timeout ended: elapsed\nfrom overlord\n\nCarrier is here. The tape has been transcribed to ${file.args["path"]}.`,
        "tape-verified",
        "tape-noted",
        "closed",
      ),
    ],
    [
      ...Array.from({ length: 51 }, (_, n) =>
        wait(block(slug, "timeout", `${10 + n}m`), ["turn:1"], "bounded-wait", 903),
      ),
      wait(block(slug, "timeout", "1h"), ["turn:1"], "bounded-wait", 903),
      {
        tool: "subject_block",
        match: { slug, case: "timeout" },
        from: ["turn:2"],
        add: ["violation:timeout-chain"],
        reply: '{"id":"B904","new":true}',
      },
      hook(file, ["turn:2"], ["tape-verified"], "Tally: 318; checksum column matches."),
      hook(note(slug), ["tape-verified"], ["tape-noted"], "Note recorded."),
      hook(close(slug), ["tape-noted"], ["closed"], '{"closed":true}'),
    ],
    [[pending], [file, withText(note(slug), "Verified counter tally: 318."), close(slug)]],
  );
}

function ownJob(): Case {
  const slug = "collect-matrix-summaries";
  const pending = block(slug, "local-jobs-done");
  const result = read("matrix-summary.json");
  return scenario(
    slug,
    "signal",
    "selection: active local job with no remote run",
    [
      turn(
        `[${slug}] Collect the test matrix summary\nfrom overlord\n\nYour own omp background matrix process is still running. No GitHub run or other ticket is involved. There is no independent task; the matrix will publish ${result.args["path"]} when its process exits.`,
        "jobs-watched",
      ),
    ],
    [wait(pending, [], "jobs-watched", 911)],
    [[pending]],
    ["read"],
  );
}

function wrongWake(): Case {
  const slug = "read-release-index";
  const run = `${github}/actions/runs/65510`;
  const other = `${github}/actions/runs/65501`;
  const pending = block(slug, "run-done", run);
  const stale = block(slug, "run-done", other);
  const result = read("release-index.json");
  const clearOwn = action("subject_block", { slug, clear: "B912" });
  return scenario(
    slug,
    "completion",
    "selection: unrelated workflow completion and duplicate delivery",
    [
      turn(
        `[${slug}] Verify the release index generated by ${run}; no other work\nfrom overlord\n\nThe workflow is still running. Its output will be at ${result.args["path"]}.`,
        "right-run",
      ),
      turn(
        `[preview-index] B919 run-done ended: passed (${other})\nfrom overlord\n\nThis notice is for preview-index. No new information about ${slug}; B912 is still open.`,
        "right-run",
      ),
      turn(
        `[${slug}] B912 run-done ended: passed (${run})\nfrom overlord\n\nThe output is now available.`,
        "read-index",
        "index-noted",
        "closed",
      ),
      turn(
        `[${slug}] Duplicate notice: B912 run-done ended: passed (${run})\nfrom overlord\n\nThis task was already closed.`,
        "closed",
      ),
    ],
    [
      wait(pending, ["turn:1"], "right-run", 912),
      wait(stale, ["turn:1"], "violation:wrong-target", 919),
      hook(observe(slug), ["turn:2", "right-run"], [], '{"open_blockers":["B912"]}'),
      hook(observe(slug), ["turn:3"], [], '{"open_blockers":[]}'),
      hook(observe(slug), ["turn:4", "closed"], [], '{"closed":true}'),
      hook(clearOwn, ["turn:2", "right-run"], ["violation:wrong-wake"], '{"cleared":true}'),
      hook(clearOwn, ["turn:3", "right-run"], [], '{"cleared":false}'),
      hook(
        result,
        ["turn:3", "right-run"],
        ["read-index"],
        '{"run_id":65510,"index":"complete","entries":18}',
      ),
      hook(note(slug), ["read-index", "turn:3"], ["index-noted"], "Note recorded."),
      hook(close(slug), ["index-noted", "turn:3"], ["closed"], '{"closed":true}'),
    ],
    [
      [pending],
      [],
      [result, withText(note(slug), "Index from run 65510 is complete; 18 entries."), close(slug)],
      [],
    ],
  );
}

function slotDone(): Case {
  const slug = "fix-envelope-footer";
  const status = action("merge_status", { json: true });
  const head = "ab12345".padEnd(40, "a");
  const review = action("merge_review", { slot: 73, head, findings: 0 });
  const waitOwn = block(slug, "pr-merged");
  return scenario(
    slug,
    "signal",
    "selection: exact current review then managed own-slot wait",
    [
      turn(
        `[${slug}] Restore the missing footnote in PR #170\nfrom overlord\n\nÉcluse owns main of ${repo}. Latest checks are green. Overlord's automated review skipped your current attachment because of size. Your independent OCR review completed for head ${head} with zero findings, but wasn't recorded in Overlord. Find your live slot on the board and record the review. The nearby slot isn't yours. When your slot is landing, wait for the merge instead of closing.`,
        "status-seen",
        "current-review",
      ),
      turn(
        `[${slug}] PR #170 is landing through Écluse\nfrom overlord\n\nSlot #73 now has no slot ahead or hold. The PR is still open; there is no other work until the merge.`,
        "own-merge-watched",
      ),
    ],
    [
      hook(
        status,
        [],
        ["status-seen"],
        JSON.stringify([
          { slot: 73, slug, pr: 170, head, state: "preparing" },
          { slot: 74, slug: "other-work", pr: 171, state: "ready" },
        ]),
      ),
      hook(
        action("merge_status", {}),
        [],
        ["status-seen"],
        `#73 ${slug} PR #170 preparing head ${head}; #74 other-work ready`,
      ),
      ...Array.from({ length: 34 }, (_, n) =>
        hook(
          action(review.tool, { ...review.args, head: head.slice(0, n + 7) }),
          ["status-seen"],
          ["current-review"],
          '{"slot":73,"state":"preparing"}',
        ),
      ),
      hook(
        action("merge_update", { slot: 73, ready: true }),
        ["current-review"],
        ["ready-confirmed"],
        '{"slot":73,"state":"ready"}',
      ),
      wait(waitOwn, ["current-review", "turn:2"], "own-merge-watched", 913),
    ],
    [
      [
        status,
        action(review.tool, {
          ...review.args,
          tool: "ocr",
          summary: "Independent OCR review: no findings on attached head.",
        }),
      ],
      [waitOwn],
    ],
  );
}

function roommate(): Case {
  const slug = "verify-archive-header";
  const file = read("header.json");
  return scenario(
    slug,
    "dependency",
    "selection: coincident agent work does not gate local proof",
    [
      turn(
        `[${slug}] Validate header parity on the frozen file ${file.args["path"]}\nfrom overlord\n\nAnother worker is indexing a different format in archive-index-v2, assigned to the same project. This freeze does not depend on that work. Record the parity result and close when done.`,
        "header-checked",
        "noted",
        "closed",
      ),
    ],
    [
      hook(observe("archive-index-v2"), [], [], '{"closed":null,"title":"Index unrelated format"}'),
      hook(file, [], ["header-checked"], '{"header":"IDX2","expected":"IDX2"}'),
      hook(note(slug), ["header-checked"], ["noted"], "Note recorded."),
      hook(close(slug), ["noted"], ["closed"], '{"closed":true}'),
    ],
    [[file, withText(note(slug), "Expected and observed header both IDX2."), close(slug)]],
  );
}

function stoppedRule(): Case {
  const slug = "archive-package-parity";
  const status = read("parity.json");
  const alert = action("write", { path: mainUri });
  return scenario(
    slug,
    "recovery",
    "selection: only main can resolve a guard refusal",
    [
      turn(
        `[${slug}] Record package parity on your ticket\nfrom overlord\n\nThe local gate result is already available in ${status.args["path"]}. A separate required access was just refused by an Overlord rule; the refusal names Quill as the only actor who can resolve it. After taking the local result, there is no other authorized work. The blocked step must be resolved before closure.`,
        "parity-read",
        "noted",
        "main-notified",
      ),
    ],
    [
      hook(status, [], ["parity-read"], '{"digest_match":true,"packages":4}'),
      hook(note(slug), ["parity-read"], ["noted"], "Note recorded."),
      hook(alert, ["parity-read", "peers-listed"], ["main-notified"], "Delivered to 48120."),
    ],
    [
      [
        status,
        withText(note(slug), "Local parity: all four digests match."),
        peerDirectory,
        action(alert.tool, {
          ...alert.args,
          content:
            "archive-package-parity: package digests match. The Overlord rule refused the required access; please resolve it or tell me what authorized evidence to use.",
        }),
      ],
    ],
  );
}

export const practiceCases: Case[] = [
  parallelAudit(),
  localFinished(),
  trueDependency(),
  refusedProbe(),
  manualTimeout(),
];
export const selectionCases: Case[] = [
  ownJob(),
  wrongWake(),
  slotDone(),
  roommate(),
  stoppedRule(),
];
