/**
 * Chips: the special words of a message drawn as one atomic token each, in the composer and in the sent bubble. A
 * chip is what the word names (a skill, a leading command, a file, a ticket); its wire text is exactly what the agent
 * reads (`/skill:<name>`, `/<name>`, `@<path>`, `[task …]`). In the composer the textarea holds each chip's label
 * (`chipLabel`) as a tracked range of its text, which `RefCards` paints as the chip and the composer deletes whole;
 * `toWire` writes the wire text back on send and copy.
 */

import { chatText } from "./chat.i18n";
import { BUILTINS, builtinCommands, inCode } from "./slash";
import { formatTaskRef, parseTaskRefs, refLabel, type TaskRef } from "./tasks";

export type Chip =
  | { readonly kind: "task"; readonly task: TaskRef }
  /** `command`: the command as typed after `/`: `skill:<name>`, or `<name>` where the agent lists the skill so. */
  | { readonly kind: "skill"; readonly name: string; readonly command: string }
  /** A command leading the message: one of the page's built-ins or one of the agent's. */
  | { readonly kind: "command"; readonly name: string }
  | { readonly kind: "file"; readonly path: string };

/** A chip in the composer: where its label sits in the text, `[start, end)`. */
export type RefRange = { readonly start: number; readonly end: number; readonly chip: Chip };

/**
 * What every label starts with: an em space, 1em wide, which the layer covers with the chip's icon, then a word
 * joiner, so a line never breaks between the icon and the name. Never typed by hand: it marks a label.
 */
export const SPACER = "\u2003\u2060";

/**
 * The agent's commands by name (no `/`), each with its description ("" when it has none); skills keyed without `skill:`,
 * `bare` naming those the agent lists without it (`/<name>` runs them), as few or none do.
 */
export type Catalog = {
  readonly skills: ReadonlyMap<string, string>;
  readonly bare: ReadonlySet<string>;
  readonly commands: ReadonlyMap<string, string>;
};

/** The chip's name as drawn. */
export function chipName(chip: Chip): string {
  switch (chip.kind) {
    case "task":
      return refLabel(chip.task);
    case "skill":
    case "command":
      return chip.name;
    case "file":
      return chip.path;
  }
}

/** The chip's text in the composer's textarea. */
export function chipLabel(chip: Chip): string {
  return SPACER + chipName(chip);
}

/** The text the agent reads for the chip. */
function chipWire(chip: Chip): string {
  switch (chip.kind) {
    case "task":
      return formatTaskRef(chip.task);
    case "skill":
      return `/${chip.command}`;
    case "command":
      return `/${chip.name}`;
    case "file":
      return `@${chip.path}`;
  }
}

/** Whether `catalog` was read and holds no skill of that name. */
export function missingSkill(chip: Chip, catalog: Catalog | null): boolean {
  return chip.kind === "skill" && catalog !== null && !catalog.skills.has(chip.name);
}

/** The chip as a screen reader names it. */
export function chipSpoken(chip: Chip, catalog: Catalog | null): string {
  switch (chip.kind) {
    case "task":
      return `ticket ${chip.task.title}`;
    case "skill":
      return missingSkill(chip, catalog)
        ? chatText("noSuchSkillSpoken", { name: chip.name })
        : chatText("skillSpoken", { name: chip.name });
    case "command":
      return chatText("commandSpoken", { name: chip.name });
    case "file":
      return chatText(chip.path.endsWith("/") ? "folderSpoken" : "fileSpoken", { path: chip.path });
  }
}

/** What a chip's hint says: the skill's or command's description, the file's path; null when nothing is known. */
export function chipHint(chip: Chip, catalog: Catalog | null): string | null {
  switch (chip.kind) {
    case "task":
      return `${chip.task.slug} · ${chip.task.title}`;
    case "skill": {
      if (missingSkill(chip, catalog)) {
        return chatText("noSuchSkillHint", { name: chip.name });
      }
      const about = catalog?.skills.get(chip.name);
      return about === undefined || about === ""
        ? chatText("skillHint", { name: chip.name })
        : about;
    }
    case "command": {
      const about =
        catalog?.commands.get(chip.name) ??
        builtinCommands().find((b) => b.name === chip.name)?.description;
      return about === undefined || about === ""
        ? chatText("commandHint", { command: chip.name })
        : about;
    }
    case "file":
      return chip.path;
  }
}

/** A chip's wire text found in a message. */
type Token = { readonly start: number; readonly end: number; readonly chip: Chip };

/** The agent's inline skill word (`skill-tokens.ts`): `/skill:<name>` starting a word and ending one. */
const SKILL = /(^|\s)\/skill:([^\s/[\]]+(?:\/[^\s/[\]]+)?)(?=\s|$)/gu;
/**
 * A file mention: `@` starting a word, then a path whose last part has an extension (`@package.json`, `@src/a.ts`) or
 * a folder (`@src/`); a scoped package (`@tanstack/react-router`) is none.
 */
const FILE = /(^|\s)@((?:[^\s@/]+\/)*(?:[^\s@/.]+\.[^\s@/]+|[^\s@/]+\/))(?=\s|$)/gu;

/** The leading `/<name>` of `text`, when it names a command or a skill the agent lists (`catalog`) or a built-in. */
function leading(text: string, catalog: Catalog | null): Token | null {
  const match = /^\/(\S+)(?=\s|$)/u.exec(text);
  const name = match?.[1];
  if (name === undefined || name.startsWith("skill:")) {
    return null;
  }
  const end = name.length + 1;
  if (catalog?.bare.has(name) === true) {
    return { chip: { command: name, kind: "skill", name }, end, start: 0 };
  }
  if (BUILTINS.some((b) => b.name === name) || catalog?.commands.has(name) === true) {
    return { chip: { kind: "command", name }, end, start: 0 };
  }
  return null;
}

/**
 * Every chip's wire text in `text`, in order and never overlapping: `[task …]` references anywhere, `/skill:<name>`
 * words, the leading command, and, with `files`, `@` paths. Skills and files inside code are text.
 */
export function scanTokens(
  text: string,
  catalog: Catalog | null,
  { files = false }: { readonly files?: boolean } = {},
): Token[] {
  const found: Token[] = [];
  let at = 0;
  for (const part of parseTaskRefs(text)) {
    if ("task" in part) {
      const end = text.indexOf("]", at) + 1;
      found.push({ chip: { kind: "task", task: part.task }, end, start: at });
      at = end;
    } else {
      at += part.text.length;
    }
  }
  const head = leading(text, catalog);
  if (head !== null) {
    found.push(head);
  }
  for (const m of text.matchAll(SKILL)) {
    const start = m.index + (m[1] ?? "").length;
    const name = m[2] ?? "";
    if (!inCode(text, start)) {
      const chip: Chip = { command: `skill:${name}`, kind: "skill", name };
      found.push({ chip, end: start + name.length + 7, start });
    }
  }
  if (files) {
    for (const m of text.matchAll(FILE)) {
      const start = m.index + (m[1] ?? "").length;
      const path = m[2] ?? "";
      if (!inCode(text, start)) {
        found.push({ chip: { kind: "file", path }, end: start + path.length + 1, start });
      }
    }
  }
  found.sort((a, b) => a.start - b.start);
  const kept: Token[] = [];
  for (const t of found) {
    const last = kept.at(-1);
    if (last === undefined || t.start >= last.end) {
      kept.push(t);
    }
  }
  return kept;
}

/**
 * A message's text with its chips written as the agent reads them. A skill, a command or a file is a word of its own there:
 * one written against other text gets a space between, or the agent would read the two as one word.
 */
export function toWire(text: string, refs: readonly RefRange[]): string {
  let out = text;
  for (const r of [...refs].sort((a, b) => b.start - a.start)) {
    const word = r.chip.kind !== "task";
    const before = word && r.start > 0 && !/\s/u.test(text[r.start - 1] ?? "") ? " " : "";
    // A label's spacer reads as a space but is none in the wire: a ticket right after takes its own.
    const ticket = refs.some((o) => o.start === r.end && o.chip.kind === "task");
    const after =
      word && r.end < text.length && (ticket || !/\s/u.test(text[r.end] ?? "")) ? " " : "";
    out = out.slice(0, r.start) + before + chipWire(r.chip) + after + out.slice(r.end);
  }
  return out;
}

/** The text of `[start, end)` as the agent reads it, every chip it touches whole: what a copy or a cut carries. */
export function wireSlice(
  text: string,
  refs: readonly RefRange[],
  start: number,
  end: number,
): string {
  let from = start;
  let to = end;
  for (const r of refs) {
    if (r.start < to && r.end > from) {
      from = Math.min(from, r.start);
      to = Math.max(to, r.end);
    }
  }
  const inside = refs
    .filter((r) => r.start >= from && r.end <= to)
    .map((r) => ({ ...r, end: r.end - from, start: r.start - from }));
  return toWire(text.slice(from, to), inside);
}

/** Wire text back into the composer's form: each chip as its label, tracked. For text the agent hands back (a rewind). */
export function fromWire(
  wire: string,
  catalog: Catalog | null,
): { readonly text: string; readonly refs: readonly RefRange[] } {
  let text = "";
  const refs: RefRange[] = [];
  let at = 0;
  for (const t of scanTokens(wire, catalog)) {
    text += wire.slice(at, t.start);
    const label = chipLabel(t.chip);
    refs.push({ chip: t.chip, end: text.length + label.length, start: text.length });
    text += label;
    at = t.end;
  }
  return { refs, text: text + wire.slice(at) };
}

/**
 * The next word typed in full that becomes a chip, or null: the first chip's wire text (no file: an `@` word is a
 * file only when chosen) outside every chip, which the caret does not touch, and, for a `/` word, that a space or a
 * line already ends.
 */
export function nextPromotion(
  text: string,
  caret: number,
  refs: readonly RefRange[],
  catalog: Catalog | null,
): Token | null {
  for (const t of scanTokens(text, catalog)) {
    const covered = refs.some((r) => r.start < t.end && r.end > t.start);
    // A ticket's `]` ends it, so the caret right after it does not hold it open.
    const closed = t.chip.kind === "task";
    const touched = caret >= t.start && (closed ? caret < t.end : caret <= t.end);
    const ended = closed || /\s/u.test(text[t.end] ?? "");
    if (!covered && !touched && ended) {
      return t;
    }
  }
  return null;
}

/**
 * `refs` with every label from `known` that sits in `text` outside them tracked again: what an undo, a redo or a drag
 * puts back as bare text. Longest label first at each spacer.
 */
export function adoptLabels(
  text: string,
  refs: readonly RefRange[],
  known: ReadonlyMap<string, Chip>,
): readonly RefRange[] {
  if (known.size === 0 || !text.includes(SPACER)) {
    return refs;
  }
  const out = [...refs];
  let at = text.indexOf(SPACER);
  while (at !== -1) {
    const here = at;
    const inside = out.some((r) => here >= r.start && here < r.end);
    let best: { label: string; chip: Chip } | null = null;
    if (!inside) {
      for (const [label, chip] of known) {
        if (text.startsWith(label, here) && (best === null || label.length > best.label.length)) {
          best = { chip, label };
        }
      }
    }
    if (best !== null) {
      out.push({ chip: best.chip, end: here + best.label.length, start: here });
      at = text.indexOf(SPACER, here + best.label.length);
    } else {
      at = text.indexOf(SPACER, here + SPACER.length);
    }
  }
  return out.length === refs.length ? refs : out.sort((a, b) => a.start - b.start);
}

/** A sent message's text split into its words and its chips, in order. */
type ChipPart = { readonly text: string } | { readonly chip: Chip };

export function parseChips(text: string, catalog: Catalog | null): ChipPart[] {
  const parts: ChipPart[] = [];
  let at = 0;
  for (const t of scanTokens(text, catalog, { files: true })) {
    if (t.start > at) {
      parts.push({ text: text.slice(at, t.start) });
    }
    parts.push({ chip: t.chip });
    at = t.end;
  }
  if (at < text.length) {
    parts.push({ text: text.slice(at) });
  }
  return parts;
}

/**
 * The composer's chips after an edit from `before` to `after`, whose new caret is `caret`: chips before the change
 * stay, those after it move with it, and one the change cut into goes whole, its remaining text taken out too. The
 * change is located from the caret, so typing a character equal to its neighbour is not mistaken for an edit inside a
 * chip.
 */
export function editRefs(
  before: string,
  after: string,
  caret: number,
  refs: readonly RefRange[],
): Edited {
  return shift({ after, before, caret, refs }, true);
}

/**
 * The chips after an undo or a redo from `before` to `after`: the browser put back text of its own, so a chip the
 * change touched stops being tracked but its text stays as it is (`adoptLabels` then tracks any label it holds).
 */
export function historyRefs(
  before: string,
  after: string,
  caret: number,
  refs: readonly RefRange[],
): Edited {
  return shift({ after, before, caret, refs }, false);
}

type Edited = { readonly text: string; readonly caret: number; readonly refs: readonly RefRange[] };

/** `editRefs` and `historyRefs`: `cutText`, whether the rest of a chip the change cut into goes too. */
function shift(
  {
    after,
    before,
    caret,
    refs,
  }: {
    readonly before: string;
    readonly after: string;
    readonly caret: number;
    readonly refs: readonly RefRange[];
  },
  cutText: boolean,
): Edited {
  if (refs.length === 0) {
    return { caret, refs, text: after };
  }
  let prefix = 0;
  while (prefix < before.length && prefix < after.length && before[prefix] === after[prefix]) {
    prefix += 1;
  }
  let suffix = 0;
  while (
    suffix < before.length &&
    suffix < after.length &&
    before[before.length - 1 - suffix] === after[after.length - 1 - suffix]
  ) {
    suffix += 1;
  }
  suffix = Math.min(suffix, Math.max(0, after.length - caret));
  const start = Math.min(prefix, before.length - suffix, after.length - suffix);
  const oldEnd = before.length - suffix;
  const delta = after.length - before.length;
  const kept: RefRange[] = [];
  const cut: { start: number; end: number }[] = [];
  for (const r of refs) {
    if (r.end <= start) {
      kept.push(r);
    } else if (r.start >= oldEnd) {
      kept.push({ ...r, end: r.end + delta, start: r.start + delta });
    } else if (cutText) {
      // What is left of it in `after`: its part before the change and its part after.
      if (r.start < start) {
        cut.push({ end: start, start: r.start });
      }
      if (r.end > oldEnd) {
        cut.push({ end: r.end + delta, start: oldEnd + delta });
      }
    }
  }
  let text = after;
  let next = caret;
  let moved = kept;
  for (const c of cut.sort((a, b) => b.start - a.start)) {
    const length = c.end - c.start;
    text = text.slice(0, c.start) + text.slice(c.end);
    if (next >= c.end) {
      next -= length;
    } else if (next > c.start) {
      next = c.start;
    }
    moved = moved.map((r) =>
      r.start >= c.end ? { ...r, end: r.end - length, start: r.start - length } : r,
    );
  }
  return { caret: next, refs: moved, text };
}

/** The caret moved off a chip's inside: to its end going forward, its start going back. */
export function snapCaret(caret: number, from: number, refs: readonly RefRange[]): number {
  const inside = refs.find((r) => caret > r.start && caret < r.end);
  if (inside === undefined) {
    return caret;
  }
  return from <= inside.start ? inside.end : inside.start;
}
