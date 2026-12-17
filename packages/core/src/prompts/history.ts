/**
 * A part's history as Settings → Roles shows it: each save (`RevisionV1`) with who made it, when and why, what it
 * changed, and a line diff of the part, or of one of its rules, between that save and now. The diff is computed here
 * from the typed revisions (`header`, `footer`, `body`, `rules`), never from the TOML `source`.
 */
import type { PartV1, RevisionV1, RuleV1 } from "@overlord/api/client/types.gen";
import { historyText } from "./history.i18n";

/** One line of a diff: kept, or only in the later text (`added`), or only in the earlier one (`removed`). */
export type DiffLine = { readonly kind: "same" | "added" | "removed"; readonly text: string };

/** A diff as it is drawn: its changed lines with a few kept around them, the other kept lines folded into a count. */
export type DiffRow = DiffLine | { readonly kind: "gap"; readonly count: number };

function linesOf(text: string): string[] {
  return text === "" ? [] : text.split("\n");
}

/**
 * The lines of `before` and `after` in order, each kept, removed or added: a longest common subsequence of lines, so a
 * line moved reads as removed then added. The common head and tail are matched first, which keeps an edit of a few
 * lines in a long part cheap.
 */
export function lineDiff(before: string, after: string): DiffLine[] {
  const a = linesOf(before);
  const b = linesOf(after);
  let head = 0;
  while (head < a.length && head < b.length && a[head] === b[head]) {
    head += 1;
  }
  let tail = 0;
  while (
    tail < a.length - head &&
    tail < b.length - head &&
    a[a.length - 1 - tail] === b[b.length - 1 - tail]
  ) {
    tail += 1;
  }
  const x = a.slice(head, a.length - tail);
  const y = b.slice(head, b.length - tail);
  const width = y.length + 1;
  // common[i * width + j]: the longest common subsequence of x[i..] and y[j..].
  const common = new Uint32Array((x.length + 1) * width);
  for (let i = x.length - 1; i >= 0; i -= 1) {
    for (let j = y.length - 1; j >= 0; j -= 1) {
      common[i * width + j] =
        x[i] === y[j]
          ? (common[(i + 1) * width + j + 1] ?? 0) + 1
          : Math.max(common[(i + 1) * width + j] ?? 0, common[i * width + j + 1] ?? 0);
    }
  }
  const out: DiffLine[] = a.slice(0, head).map((text) => ({ kind: "same", text }));
  let i = 0;
  let j = 0;
  while (i < x.length || j < y.length) {
    if (i < x.length && j < y.length && x[i] === y[j]) {
      out.push({ kind: "same", text: x[i] as string });
      i += 1;
      j += 1;
    } else if (
      i < x.length &&
      (j === y.length || (common[(i + 1) * width + j] ?? 0) >= (common[i * width + j + 1] ?? 0))
    ) {
      // On a tie the earlier text's line goes first: a reworded line reads as removed, then added.
      out.push({ kind: "removed", text: x[i] as string });
      i += 1;
    } else {
      out.push({ kind: "added", text: y[j] as string });
      j += 1;
    }
  }
  for (const text of a.slice(a.length - tail)) {
    out.push({ kind: "same", text });
  }
  return out;
}

/** `lines` with each run of kept lines farther than `context` lines from a change folded into a gap. */
export function foldDiff(lines: readonly DiffLine[], context = 3): DiffRow[] {
  const near = lines.map(() => false);
  lines.forEach((line, at) => {
    if (line.kind !== "same") {
      for (
        let k = Math.max(0, at - context);
        k <= Math.min(lines.length - 1, at + context);
        k += 1
      ) {
        near[k] = true;
      }
    }
  });
  const out: DiffRow[] = [];
  let folded = 0;
  lines.forEach((line, at) => {
    if (near[at]) {
      if (folded > 0) {
        out.push({ count: folded, kind: "gap" });
        folded = 0;
      }
      out.push(line);
    } else {
      folded += 1;
    }
  });
  if (folded > 0) {
    out.push({ count: folded, kind: "gap" });
  }
  return out;
}

/** Whether `lines` hold a change. */
export function differs(lines: readonly DiffLine[]): boolean {
  return lines.some((l) => l.kind !== "same");
}

/** A part's text, block by block and rule by rule, as a revision or the part now holds it. */
export type PartDoc = Pick<RevisionV1, "header" | "footer" | "body" | "rules">;

/** The part now, in the shape of a revision. */
export function docOfPart(part: PartV1): PartDoc {
  return {
    body: part.body?.template ?? null,
    footer: part.footer?.template ?? null,
    header: part.header?.template ?? null,
    rules: part.rules,
  };
}

/** Where a rule is read: nothing for its default place (a shipped rule's own, last for a rule of the workspace's own). */
function placeText(place: RuleV1["place"]): string[] {
  switch (place.at) {
    case "shipped":
      return [];
    case "first":
      return [historyText("readFirst")];
    case "after":
      return [historyText("readAfter", { rule: place.rule })];
  }
}

/**
 * A rule as its history compares it: its body, then each example as the prompt writes it, then whether it is off, when
 * it applies and where it is read. Empty for a rule the part does not hold.
 */
export function ruleText(rule: RuleV1 | undefined): string {
  if (rule === undefined) {
    return "";
  }
  return [
    rule.template.trim(),
    // i18n-ignore: the prompt's own markup
    ...rule.examples.map((e) => `<example kind="${e.kind}">${e.text.trim()}</example>`),
    ...(rule.active ? [] : [historyText("switchedOffMark")]),
    ...(rule.when === "userUnnamed" ? [historyText("onlyUnnamed")] : []),
    ...placeText(rule.place),
  ].join("\n");
}

/** A part's whole text as its history compares it: its header, each rule in a `<rule id>` block, its footer. */
export function partText(doc: PartDoc): string {
  if (doc.body !== null) {
    return doc.body.trim();
  }
  const blocks: string[] = [];
  const header = doc.header?.trim() ?? "";
  if (header !== "") {
    blocks.push(header);
  }
  for (const rule of doc.rules) {
    // i18n-ignore: the prompt's own markup
    blocks.push(`<rule id="${rule.id}">\n${ruleText(rule)}\n</rule>`);
  }
  const footer = doc.footer?.trim() ?? "";
  if (footer !== "") {
    blocks.push(footer);
  }
  return blocks.join("\n\n");
}

/** Rule `id` of `doc`, if it holds one. */
export function ruleOf(doc: PartDoc, id: string): RuleV1 | undefined {
  return doc.rules.find((r) => r.id === id);
}

/** Whether `after` differs from `before` by its switch alone: a save that turned the rule on or off and nothing else. */
function switchedOnly(before: RuleV1, after: RuleV1): boolean {
  return (
    before.active !== after.active &&
    ruleText({ ...before, active: after.active }) === ruleText(after)
  );
}

/** What a save changed, in a few words: its blocks, then its rules by id (`ask edited`, `red-ci added`). */
export function changeOf(before: PartDoc | null, after: PartDoc): string {
  const said: string[] = [];
  if (before === null) {
    return historyText("firstSave");
  }
  for (const [block, name] of [
    ["header", "blockHeader"],
    ["body", "blockBody"],
    ["footer", "blockFooter"],
  ] as const) {
    if ((before[block] ?? "") !== (after[block] ?? "")) {
      said.push(historyText("nameEdited", { name: historyText(name) }));
    }
  }
  for (const rule of after.rules) {
    const was = ruleOf(before, rule.id);
    if (was === undefined) {
      said.push(historyText("idAdded", { id: rule.id }));
    } else if (switchedOnly(was, rule)) {
      said.push(historyText(rule.active ? "idSwitchedOn" : "idSwitchedOff", { id: rule.id }));
    } else if (ruleText(was) !== ruleText(rule)) {
      said.push(historyText("idEdited", { id: rule.id }));
    }
  }
  for (const rule of before.rules) {
    if (ruleOf(after, rule.id) === undefined) {
      said.push(historyText("idDeleted", { id: rule.id }));
    }
  }
  return said.length === 0 ? historyText("noChange") : said.join(" · ");
}

/** One save as a history lists it: the revision, what it changed from the save before it, whether it is the text now. */
export type HistoryEntry = {
  readonly revision: RevisionV1;
  readonly change: string;
  readonly newest: boolean;
};

/** The part's saves, newest first, each with what it changed. */
export function partHistory(revisions: readonly RevisionV1[]): HistoryEntry[] {
  const out = revisions.map((revision, at) => ({
    change: changeOf(at === 0 ? null : (revisions[at - 1] as RevisionV1), revision),
    newest: at === revisions.length - 1,
    revision,
  }));
  return out.reverse();
}

/**
 * The saves that changed rule `id`, newest first, each with what it did to the rule; the newest of them is the rule as
 * it reads now. The first save counts when it holds the workspace's own version of the rule (an edit of a shipped rule,
 * a rule of the workspace's own); a save that left the rule as it was is not listed.
 */
export function ruleHistory(revisions: readonly RevisionV1[], id: string): HistoryEntry[] {
  const out: HistoryEntry[] = [];
  revisions.forEach((revision, at) => {
    const now = ruleOf(revision, id);
    const before = at === 0 ? undefined : ruleOf(revisions[at - 1] as RevisionV1, id);
    let change: string | null = null;
    if (at === 0) {
      if (now !== undefined && (now.origin === "workspace" || now.edited)) {
        change = historyText(now.origin === "workspace" ? "added" : "edited");
      }
    } else if (before === undefined && now !== undefined) {
      change = historyText("added");
    } else if (before !== undefined && now === undefined) {
      change = historyText("deleted");
    } else if (before !== undefined && now !== undefined && ruleText(before) !== ruleText(now)) {
      change = switchedOnly(before, now)
        ? historyText(now.active ? "switchedOn" : "switchedOff")
        : historyText(now.origin === "workspace" || now.edited ? "edited" : "backToShipped");
    }
    if (change !== null) {
      out.push({ change, newest: false, revision });
    }
  });
  return out.reverse().map((entry, at) => (at === 0 ? { ...entry, newest: true } : entry));
}

/** The ids of the rules some save in `revisions` changed: the rules with a history to open. */
export function rulesWithHistory(revisions: readonly RevisionV1[]): ReadonlySet<string> {
  const ids = new Set(revisions.flatMap((r) => r.rules.map((rule) => rule.id)));
  return new Set([...ids].filter((id) => ruleHistory(revisions, id).length > 0));
}

/** Who made a save: the user through Settings, or the migration that carried an older prompt over. */
export function byText(by: string): string {
  switch (by) {
    case "user":
      return historyText("byUser");
    case "migration":
      return historyText("byMigration");
    default:
      return by;
  }
}

/** The confirm of part `part`, read by `roles` roles, going back to revision `rev`. */
export function restoreWords(part: string, rev: number, roles: number) {
  return {
    button: historyText("restoreFor", { n: roles }),
    title: historyText("restorePart", { part, rev }),
  };
}

/** The confirm of rule `rule` of part `part`, read by `roles` roles, going back to revision `rev`. */
export function restoreRuleWords(rule: string, part: string, rev: number, roles: number) {
  return {
    button: historyText("restoreFor", { n: roles }),
    title: historyText("restoreRule", { part, rev, rule }),
  };
}

/** The confirm of shipped part `part`, read by `roles` roles, reading as shipped again: every edit of it dropped. */
export function resetWords(part: string, roles: number) {
  return {
    button: historyText("resetFor", { n: roles }),
    title: historyText("resetPart", { part }),
  };
}

/** The confirm of shipped rule `rule` of part `part` reading as shipped again. */
export function resetRuleWords(rule: string, part: string, roles: number) {
  return {
    button: historyText("resetFor", { n: roles }),
    title: historyText("resetRule", { part, rule }),
  };
}
