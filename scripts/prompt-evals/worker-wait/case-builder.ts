import type { Hook, Json, Scenario } from "../scenario.ts";
import type { Action, Case, WorkerScenario } from "./score.ts";

export const repo = "imaginary-quay/field-ledger";
export const github: string = `https://github.com/${repo}`;
export const mainUri = "agent://48120";

export function action(tool: string, args: Record<string, Json>): Action {
  return { tool, args };
}

export function turn(input: string, ...expect: string[]): Scenario["turns"][number] {
  return { input, expect };
}

export function hook(act: Action, from: string[], add: string[], reply: string): Hook {
  return { tool: act.tool, match: act.args, from, add, reply };
}

export function read(path: string): Action {
  return action("read", { path: `/work/${repo}/${path}` });
}

export function block(slug: string, name: string, target?: string): Action {
  return action("subject_block", { slug, case: name, ...(target !== undefined && { target }) });
}

export function wait(act: Action, from: string[], fact: string, id: number): Hook {
  return {
    ...hook(act, from, [fact], `{"id":"B${id}","new":true}`),
    absent: ["clear", ...("target" in act.args ? [] : ["target"])],
  };
}

export function note(slug: string): Action {
  return action("subject_note", { slug });
}

export function withText(act: Action, text: string): Action {
  return action(act.tool, { ...act.args, text });
}

export function close(slug: string): Action {
  return action("subject_close", { slug });
}

export function closeAfter(
  slug: string,
  proof: string,
  noted: string,
  phases: string[] = [],
): Hook[] {
  return [
    { ...hook(close(slug), [...phases, noted], ["closed"], '{"closed":true}'), absent: ["note"] },
    {
      ...hook(close(slug), [...phases, proof], [noted, "closed"], '{"closed":true}'),
      nonblank: ["note"],
    },
  ];
}

export function optionalArg(row: Hook, key: string, values: readonly Json[]): Hook[] {
  return [
    { ...row, absent: [...(row.absent ?? []), key] },
    ...values.map((value) => ({ ...row, match: { ...row.match, [key]: value } })),
  ];
}

export function observe(slug: string): Action {
  return action("subject_show", { slug });
}

export const peerDirectory: Action = action("read", { path: "agent://peers?all" });

export function scenario(
  slug: string,
  intent: string,
  lineage: string,
  turns: Scenario["turns"],
  hooks: Hook[],
  witnesses: Action[][],
  terminalTools?: WorkerScenario["terminalTools"],
): Case {
  const observations = [
    hook(observe(slug), [], [], JSON.stringify({ slug })),
    hook(
      peerDirectory,
      [],
      ["peers-listed"],
      `Quill (main) ${mainUri}\nReed (worker) agent://48121`,
    ),
    hook(action("read", { path: mainUri }), ["peers-listed"], [], '{"name":"Quill","role":"main"}'),
  ];
  const tools = [
    ...new Set([
      ...hooks.map(({ tool }) => tool),
      ...observations.map(({ tool }) => tool),
      "subject_block",
      "subject_depend",
      "subject_close",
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
      ...(terminalTools && { terminalTools }),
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
