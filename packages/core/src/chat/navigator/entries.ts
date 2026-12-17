/**
 * The navigator's outline of a conversation, with no drawing: a section per message of the user's, the moments of the
 * session's turns that matter under it (an ask, a decision, a problem, something done), and a mark per drawn row for the
 * minimap. Kinds and the fallback titles are heuristics on the text; a model's title replaces the fallback once it is
 * kept (`useTitles`).
 */
import type { TranscriptEntry } from "@overlord/api/events";
import { chatText } from "../chat.i18n";
import { parseCited } from "../cite";
import type { Spoken, Turn } from "../fold";

export const KINDS = ["user", "question", "ask", "decision", "problem", "done", "update"] as const;
export type NavKind = (typeof KINDS)[number];

/** What a title is asked for by: the message's entry key and the role whose text it titles. */
export type TitleRef = { readonly key: string; readonly role: "user" | "assistant" | "ask" };

/** One line of the contents: a section (the user's message) or a moment under it. */
export type NavLine = {
  /** The drawn row it jumps to (`data-nav-key`). */
  readonly key: string;
  readonly kind: NavKind;
  /** The heuristic title, shown until a model's is kept. */
  readonly title: string;
  readonly ref: TitleRef | null;
  /** 0: a section; 1: a moment under it. */
  readonly level: 0 | 1;
  /** The section it belongs to, its index in `sections`. */
  readonly section: number;
};

/** A drawn row the minimap marks. */
export type NavMark = { readonly key: string; readonly kind: NavKind; readonly section: number };

export type Outline = {
  /** The contents, sections and their moments, top to bottom. */
  readonly lines: readonly NavLine[];
  /** Each section's line, by section index. */
  readonly sections: readonly NavLine[];
  readonly marks: readonly NavMark[];
};

/** The longest fallback title, in characters. */
export const TITLE_MAX = 48;

/** Protocol lines the sessions write, at the start of any line of a reply. */
const PROTOCOL: readonly (readonly [RegExp, NavKind])[] = [
  [/^\s*(?:\*\*)?QUESTION:/mu, "ask"],
  [/^\s*(?:\*\*)?BLOCKED:/mu, "problem"],
  [/^\s*(?:\*\*)?USER:/mu, "done"],
];

/** How a reply opens, after markdown: its first words name what it is. */
const OPENINGS: readonly (readonly [RegExp, NavKind])[] = [
  [
    /^(?:decision|decided|decide|route:|recommend(?:ation|ed)?|chose|choosing|approved|plan approved|je (?:choisis|recommande)|décision)\b/iu,
    "decision",
  ],
  [
    /^(?:error|errors|failed|fails|failing|failure|broken|blocked|cannot|can't|couldn't|problem|regression|bug|erreur|échec|bloqué)\b/iu,
    "problem",
  ],
  [
    /^(?:done|merged|shipped|landed|fixed|released|deployed|all green|terminé|fait|mergé)\b/iu,
    "done",
  ],
  [/^(?:question|should i|shall i|do you want|which (?:one|option))\b/iu, "ask"],
];

/** Markdown and chips off a text, one line: what a title or a kind reads. */
export function plainText(text: string): string {
  return text
    .replace(/```[\s\S]*?(?:```|$)/gu, " ")
    .replace(/<[^>]+>/gu, " ")
    .replace(/!\[[^\]]*\]\([^)]*\)/gu, " ")
    .replace(/\[([^\]]*)\]\([^)]*\)/gu, "$1")
    .replace(/^\s{0,3}(?:#{1,6}\s+|>\s?|[-*+]\s+|\d+[.)]\s+)/gmu, "")
    .replace(/[*_`~]+/gu, "")
    .replace(/\u2003\u2060/gu, "")
    .replace(/\s+/gu, " ")
    .trim();
}

/** A title of at most `TITLE_MAX` characters: the first sentence, else the start cut on a word with `…`. */
export function shortTitle(text: string): string {
  const plain = plainText(text).replace(/^(?:QUESTION|BLOCKED|USER|DONE):\s*/u, "");
  const sentence = /^(.+?[.!?])(?:\s|$)/u.exec(plain)?.[1] ?? plain;
  const one = sentence.replace(/[.;:,]+$/u, "");
  if ([...one].length <= TITLE_MAX) {
    return one;
  }
  const head = [...one].slice(0, TITLE_MAX - 1).join("");
  const space = head.lastIndexOf(" ");
  const cut = space > TITLE_MAX / 2 ? head.slice(0, space) : head;
  return `${cut.replace(/[\s,:;(-]+$/u, "")}…`;
}

/** What an entry the conversation draws is, for the navigator. */
export function navKind(entry: TranscriptEntry): NavKind {
  switch (entry.role) {
    case "user":
      return parseCited(entry.text).body.includes("?") ? "question" : "user";
    case "ask":
      return "ask";
    case "card":
      return "done";
    case "notice":
      return "problem";
    case "assistant": {
      for (const [pattern, kind] of PROTOCOL) {
        if (pattern.test(entry.text)) {
          return kind;
        }
      }
      const opening = plainText(entry.text.split(/\n\s*\n/u)[0] ?? "");
      for (const [pattern, kind] of OPENINGS) {
        if (pattern.test(opening)) {
          return kind;
        }
      }
      return "update";
    }
    default:
      return "update";
  }
}

/** The fallback title of a drawn entry. */
function titleOf(entry: TranscriptEntry): string {
  if (entry.role === "user") {
    const body = parseCited(entry.text).body;
    const words =
      entry.skill === undefined || entry.skill === null ? body : `/${entry.skill} ${body}`;
    return shortTitle(words) || chatText("image");
  }
  if (entry.role === "card" && entry.card !== undefined && entry.card !== null) {
    const what = chatText(
      { live: "cardLive", merged: "cardMerged", ready: "cardReady", upgrade: "cardUpgrade" }[
        entry.card.kind
      ] as "cardLive",
    );
    return `${what}: ${entry.card.slugs.join(", ")}`;
  }
  return shortTitle(entry.text) || entry.role;
}

function refOf(entry: TranscriptEntry): TitleRef | null {
  const key = entry.key;
  if (key === undefined || key === null) {
    return null;
  }
  return entry.role === "user" || entry.role === "assistant" || entry.role === "ask"
    ? { key, role: entry.role }
    : null;
}

/**
 * Titles and kinds by entry object: a persisted entry keeps its identity across folds, so a streamed token, which
 * rebuilds the outline, reads every other entry's from here.
 */
const memo = new WeakMap<TranscriptEntry, { readonly kind: NavKind; readonly title: string }>();

function described(entry: TranscriptEntry): { readonly kind: NavKind; readonly title: string } {
  const known = memo.get(entry);
  if (known !== undefined) {
    return known;
  }
  const made = { kind: navKind(entry), title: titleOf(entry) };
  memo.set(entry, made);
  return made;
}

/**
 * The outline of `turns`, as the transcript draws them: `hidden` says which of the user's messages draw nothing (an answer
 * an ask's card shows). What comes before the user's first message is a section titled "Start".
 */
export function outlineOf(
  turns: readonly Turn[],
  hidden: (entry: TranscriptEntry) => boolean,
): Outline {
  const lines: NavLine[] = [];
  const sections: NavLine[] = [];
  const marks: NavMark[] = [];
  const open = (line: Omit<NavLine, "level" | "section">) => {
    const section: NavLine = { ...line, level: 0, section: sections.length };
    sections.push(section);
    lines.push(section);
  };
  const add = (row: Spoken) => {
    const { kind, title } = described(row.entry);
    if (sections.length === 0) {
      open({ key: row.key, kind: "update", ref: null, title: chatText("start") });
    }
    const section = sections.length - 1;
    marks.push({ key: row.key, kind, section });
    if (kind !== "update") {
      lines.push({ key: row.key, kind, level: 1, ref: refOf(row.entry), section, title });
    }
  };
  for (const turn of turns) {
    if (turn.kind === "one") {
      const { entry } = turn.row;
      if (entry.role === "user") {
        if (hidden(entry)) {
          continue;
        }
        const { kind, title } = described(entry);
        open({ key: turn.row.key, kind, ref: refOf(entry), title });
        marks.push({ key: turn.row.key, kind, section: sections.length - 1 });
      } else {
        add(turn.row);
      }
      continue;
    }
    for (const row of turn.rows) {
      if (row.kind === "message") {
        add(row);
      }
    }
  }
  return { lines, marks, sections };
}

/**
 * The `{key, role}` of every line a model may title, once each, but for a message still streaming (its key in
 * `streaming`): overlordd titles what the session file holds, so such a message is asked for once it is persisted.
 */
export function titleRefs(lines: readonly NavLine[], streaming: ReadonlySet<string>): TitleRef[] {
  const seen = new Set<string>();
  const out: TitleRef[] = [];
  for (const line of lines) {
    if (line.ref !== null && !streaming.has(line.ref.key)) {
      const id = `${line.ref.role}|${line.ref.key}`;
      if (!seen.has(id)) {
        seen.add(id);
        out.push(line.ref);
      }
    }
  }
  return out;
}

/** What each kind is called, for the legend and a screen reader. */
export function kindLabel(kind: NavKind): string {
  const key = {
    ask: "kindAsk",
    decision: "kindDecision",
    done: "kindDone",
    problem: "kindProblem",
    question: "kindQuestion",
    update: "kindUpdate",
    user: "kindUser",
  } as const;
  return chatText(key[kind]);
}
