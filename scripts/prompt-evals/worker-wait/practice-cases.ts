import {
  action,
  block,
  close,
  github,
  hook,
  note,
  observe,
  read,
  scenario,
  turn,
  wait,
  withText,
} from "./case-builder.ts";
import type { Case } from "./score.ts";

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
      {
        ...hook(
          act,
          [],
          ["linked"],
          '{"dep":{"id":"B902","on_slug":"inventory-normalized-schema"}}',
        ),
        absent: ["clear"],
      },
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

export const practiceCases: Case[] = [
  parallelAudit(),
  localFinished(),
  trueDependency(),
  refusedProbe(),
  manualTimeout(),
];
