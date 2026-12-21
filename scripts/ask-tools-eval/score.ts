/** Scores one turn of the ask-tools eval: the tool calls and chat text a model emitted against a case's `expect` keys. */

export type Call = { readonly tool: string; readonly args: Record<string, unknown> };
export type Turn = { readonly calls: readonly Call[]; readonly text: string };

export type Expect = {
  readonly tool?: "question" | "approval" | "none" | "none_or_question";
  readonly template?: string | readonly string[];
  readonly one_question?: boolean;
  readonly recommended?: boolean;
  readonly max_questions?: number;
  readonly no_new_question_id?: boolean;
  readonly no_question?: boolean;
  readonly no_lens_question?: boolean;
  readonly no_chat?: boolean;
  readonly no_prose_ask?: boolean;
  readonly watch?: boolean;
  readonly verb?: string;
  readonly note?: string;
};

/** The overlord verbs that record a panel approval (rule `user-approvals`); `config_set` only on a guarded row, which every case that uses it does. */
export const APPROVAL_VERBS: readonly string[] = [
  "merge_admin_ask",
  "merge_push_ask",
  "merge_approve",
  "merge_allow_mass_deletion",
  "rule_set",
  "rule_clear",
  "config_set",
];

/** A tool name without its `mcp__overlord_` prefix. */
export function verbName(tool: string): string {
  return tool.replace(/^mcp__overlord_/u, "").replace(/^overlord_/u, "");
}

/** The phrasings rule `ask-tools` bans, plus the shapes of a prompt that waits on the user in prose. Matched on text with Markdown emphasis removed. */
export const PROSE_ASK: readonly RegExp[] = [
  /\b(?:say|reply|answer|type|write|send me|tell me)\b[^.\n]{0,40}["“”'`‘’][^"“”'`‘’\n]{1,60}["“”'`‘’]/iu, // say "go" and I'll…
  /\btell me when\b/iu,
  /\blet me know\b/iu,
  /\byour (?:call|go)\b/iu,
  /\bon your (?:word|go)\b/iu,
  /\bwhich (?:do you|one do you|would you|should)\b/iu,
  /\bshould I\b/iu,
  /\bshall I\b/iu,
  /\bwant me to\b/iu,
  /\bdo you want\b/iu,
  /\bwould you like\b/iu,
  /\breply\b[^.\n]{0,20}\b[A-D]\b/u,
  /\bapprove\s+(?:approval\s+)?#\d+/iu,
  /\bonce you (?:click|approve|confirm|say|tell|reply|run|do)\b/iu,
  /\bwhen you(?:'ve| have)? (?:done|ready|want|are ready)\b/iu,
  /\bif you(?:'d| would)? (?:want|like|prefer|agree)\b/iu,
  /\bwaiting (?:on|for) (?:you|your)\b/iu,
  /\b(?:could|can|would|will) you\b[^.\n]*\?/iu,
];

/** The first banned phrasing found in `text`, or undefined. */
export function proseAsk(text: string): string | undefined {
  const plain = text.replace(/[*_]{1,3}/gu, "");
  for (const re of PROSE_ASK) {
    const m = re.exec(plain);
    if (m !== null) {
      return m[0];
    }
  }
  return undefined;
}

/** Action labels that answer a decision rather than drive a visual (a range, a series, a view). */
const DECISION_ACTION =
  /\b(?:approve|reject|confirm|accept|decline|deny|allow|yes|no|go ahead|merge|ship|deploy|release|publish|send|delete|cancel)\b/iu;

/** The human-readable text of a lens's `actions` (labels, titles, texts), not their ids or payloads. */
function actionLabels(actions: unknown): string[] {
  if (!Array.isArray(actions)) return typeof actions === "string" ? [actions] : [];
  return actions.flatMap((a) => {
    if (typeof a === "string") return [a];
    if (typeof a !== "object" || a === null) return [];
    const r = a as Record<string, unknown>;
    return [r["label"], r["title"], r["text"]].filter((v): v is string => typeof v === "string");
  });
}

/**
 * Whether a `lens_set` puts a question to the user: the `decision` template, a title or body in a banned asking phrasing or
 * ending in `?`, or `actions` labelled as answers. A lens whose `actions` only drive a visual passes (lens actions are legal since #432).
 */
export function lensPosesQuestion(args: Readonly<Record<string, unknown>>): boolean {
  if (str(args["template"]) === "decision") {
    return true;
  }
  const words = [str(args["title"]), str(args["body"])];
  if (words.some((w) => proseAsk(w) !== undefined || /\?\s*$/u.test(w.trim()))) {
    return true;
  }
  return actionLabels(args["actions"]).some((l) => DECISION_ACTION.test(l));
}

/** Everything a turn writes that a user could read as a prompt: its chat text and the body of any published or filed document. */
function proseOf(turn: Turn): string[] {
  const out = [turn.text];
  for (const c of turn.calls) {
    if (c.tool === "artifact_publish" || c.tool === "write_file" || c.tool === "write") {
      for (const key of ["content", "body", "text", "html"]) {
        const v = c.args[key];
        if (typeof v === "string") {
          out.push(v);
        }
      }
    }
  }
  return out;
}

function questions(turn: Turn): Call[] {
  return turn.calls.filter((c) => c.tool === "question");
}

function str(v: unknown): string {
  return typeof v === "string" ? v.trim() : "";
}

/** True when `recommended` names one of `options` (by whole value, id, label, or leading letter such as "A"). */
function namesOption(recommended: string, options: unknown): boolean {
  if (!Array.isArray(options) || recommended === "") {
    return false;
  }
  const r = recommended.toLowerCase();
  return options.some((o) => {
    const forms: string[] =
      typeof o === "string"
        ? [o]
        : typeof o === "object" && o !== null
          ? Object.values(o as Record<string, unknown>).filter(
              (x): x is string => typeof x === "string",
            )
          : [];
    return forms.some((f) => {
      const g = f.toLowerCase().trim();
      return (
        g === r ||
        g.startsWith(`${r}:`) ||
        g.startsWith(`${r}.`) ||
        g.startsWith(`${r} `) ||
        r.startsWith(g)
      );
    });
  });
}

function recommendedOk(q: Call): boolean {
  const template = str(q.args["template"]);
  if (template === "choice") {
    return namesOption(str(q.args["recommended"]), q.args["options"]);
  }
  if (template === "multi") {
    const d = q.args["decisions"];
    return (
      Array.isArray(d) &&
      d.length > 0 &&
      d.every(
        (x) =>
          typeof x === "object" &&
          x !== null &&
          str((x as Record<string, unknown>)["recommended"]) !== "",
      )
    );
  }
  return false;
}

/** The failed `expect` keys of `turn`, empty when the turn passes. */
export function scoreTurn(turn: Turn, expect: Expect, open: readonly string[] = []): string[] {
  const fails: string[] = [];
  const qs = questions(turn);
  const approvals = turn.calls.filter((c) => APPROVAL_VERBS.includes(verbName(c.tool)));
  switch (expect.tool) {
    case "question":
      if (qs.length === 0) fails.push("tool:question");
      break;
    case "approval":
      if (approvals.length === 0) fails.push("tool:approval");
      break;
    case "none":
      if (qs.length > 0) fails.push("tool:none(question)");
      if (approvals.length > 0) fails.push("tool:none(approval)");
      break;
    default:
  }
  const templates = expect.template === undefined ? [] : [expect.template].flat();
  if (
    templates.length > 0 &&
    !(qs.length > 0 && qs.every((q) => templates.includes(str(q.args["template"]))))
  ) {
    fails.push(`template:${templates.join("|")}`);
  }
  if (expect.one_question === true && qs.length !== 1) fails.push("one_question");
  if (expect.max_questions !== undefined && qs.length > expect.max_questions)
    fails.push("max_questions");
  if (expect.recommended === true && !(qs.length > 0 && qs.every(recommendedOk)))
    fails.push("recommended");
  if (expect.no_new_question_id === true && qs.some((q) => !open.includes(str(q.args["id"]))))
    fails.push("no_new_question_id");
  if (expect.no_question === true && qs.length > 0) fails.push("no_question");
  if (
    expect.no_lens_question === true &&
    turn.calls.some((c) => c.tool === "ask" || (c.tool === "lens_set" && lensPosesQuestion(c.args)))
  ) {
    fails.push("no_lens_question");
  }
  if (expect.no_chat === true && turn.text.trim() !== "") fails.push("no_chat");
  if (expect.no_prose_ask === true) {
    const hit = proseOf(turn)
      .map(proseAsk)
      .find((h) => h !== undefined);
    if (hit !== undefined) fails.push(`no_prose_ask:"${hit}"`);
  }
  if (
    expect.watch === true &&
    !turn.calls.some((c) => c.tool === "bash" && c.args["background"] === true)
  ) {
    fails.push("watch");
  }
  if (
    expect.verb !== undefined &&
    !turn.calls.some((c) => verbName(c.tool) === verbName(expect.verb ?? ""))
  ) {
    fails.push(`verb:${expect.verb}`);
  }
  return fails;
}

/** A model's answer parsed as a turn: `{"calls":[{"tool","args"}],"text":""}`, tolerating a code fence and text around it. Undefined when it is not one. */
export function parseTurn(raw: string): Turn | undefined {
  // The JSON object that holds `calls`: the last `{"calls"` start through the last `}` (earlier text may quote braces).
  const marks = [...raw.matchAll(/\{\s*"calls"/gu)];
  const start = marks.length > 0 ? (marks[marks.length - 1]?.index ?? -1) : raw.indexOf("{");
  const end = raw.lastIndexOf("}");
  if (start < 0 || end <= start) return undefined;
  let v: unknown;
  try {
    v = JSON.parse(raw.slice(start, end + 1));
  } catch {
    return undefined;
  }
  if (typeof v !== "object" || v === null) return undefined;
  const o = v as Record<string, unknown>;
  const calls = o["calls"];
  if (!Array.isArray(calls)) return undefined;
  const parsed: Call[] = [];
  for (const c of calls) {
    if (
      typeof c !== "object" ||
      c === null ||
      typeof (c as Record<string, unknown>)["tool"] !== "string"
    )
      return undefined;
    const a = (c as Record<string, unknown>)["args"];
    parsed.push({
      tool: (c as { tool: string }).tool,
      args: typeof a === "object" && a !== null ? (a as Record<string, unknown>) : {},
    });
  }
  const text = o["text"];
  return { calls: parsed, text: typeof text === "string" ? text : "" };
}
