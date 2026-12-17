/**
 * Citations: an excerpt of the conversation the user's next message is about. They travel inside the message text, so
 * steering, the queue, the agent's session file and the terminal all carry them unchanged: at the top of the message, one
 * block per citation, a marker line (who said it, when, and the cited entry's key) then the excerpt as a markdown
 * quote, then the user's comment on it if any, each line under `↳`, a blank line between blocks, then the message
 * itself. A commented block's marker says what the `↳` lines are, so the session reads which comment answers which
 * excerpt.
 *
 *   [cite · from w1 · 2026-11-27T06:12:00.000Z · assistant:1764223920000] What follows is about this excerpt; …
 *   > the excerpt, every line quoted
 *   ↳ the comment, every line marked
 *
 *   The message.
 *
 * A part of an artifact (`features/artifacts`) is cited with its own marker: which artifact, where in it (a CSS
 * selector), its title and file; the quote and the comment follow in the same shape.
 *
 *   [cite · artifact art-k3j9x2qd · section#plans > div.card:nth-of-type(2)] What follows is about this part of the artifact "Billing options" (/abs/path/index.html); open it before answering.
 *
 * A Keep in mind note is cited with its own marker (id and level); the quote is the note's text, then its command, links
 * and end condition, one per line (`brief/noteCitation.ts`).
 *
 *   [cite · note H · warn] What follows is a note the user keeps in mind (…); act on it as written.
 *
 * `parseCited` reads back only blocks at the very top, so a message that merely mentions the format stays text.
 */
import { createContext, useContext } from "react";
import { chatText } from "./chat.i18n";

/** Where an excerpt was said. `key` is the cited entry's `entryKey`, the same live and persisted; null unknown. */
export type CiteSource = {
  readonly key: string | null;
  readonly author: string;
  readonly at: number | null;
};

/** Where an excerpt of an artifact was cited: the artifact, its title and file as the session published them, and the selector in the page. */
export type ArtifactSource = {
  readonly kind: "artifact";
  readonly id: string;
  readonly title: string;
  readonly file: string;
  readonly selector: string;
};

/** Where an excerpt came from: a Keep in mind note, with the id and level it was pinned under. */
export type NoteSource = {
  readonly kind: "note";
  readonly id: string;
  readonly level: string;
};

/**
 * Where an excerpt came from: an item the user cited with `%` or its Cite (a question waiting on them, an approval, a
 * dashboard card), by its `%` handle and what it is (`question`, `approval`, `card`).
 */
export type ItemSource = {
  readonly kind: "item";
  readonly ref: string;
  readonly what: string;
};

/** Where an excerpt came from: a message of the conversation, a part of an artifact, a note, or a cited item. */
export type CitationSource = CiteSource | ArtifactSource | NoteSource | ItemSource;

/** `comment`: the user's words on this excerpt alone, sent under it; absent or empty for a bare citation. */
export type Citation = {
  readonly excerpt: string;
  readonly source: CitationSource;
  readonly comment?: string;
};

/**
 * A chat's cite function: a citation, and `queueKey` to make it replace an unsent one queued under the same key. The
 * dock holds one per mounted chat (`useDockController`), a citation being sent to the chat that drew the page.
 */
export type CiteSink = (citation: Citation, queueKey?: string) => void;

/** A mounted chat as the dock sees it: where to cite into, and the queue keys of the citations waiting unsent. */
export type CiteChannel = { readonly cite: CiteSink; readonly queued: ReadonlySet<string> };

export function isArtifactSource(source: CitationSource): source is ArtifactSource {
  return "kind" in source && source.kind === "artifact";
}

export function isMessageSource(source: CitationSource): source is CiteSource {
  return !("kind" in source);
}

export function isNoteSource(source: CitationSource): source is NoteSource {
  return "kind" in source && source.kind === "note";
}

export function isItemSource(source: CitationSource): source is ItemSource {
  return "kind" in source && source.kind === "item";
}

/** `text` on one line. */
function oneLine(text: string): string {
  return text.replace(/\s+/gu, " ").trim();
}

/**
 * `artifact`'s source at `selector`, in a form its marker reads back exactly, whatever the page sent: everything on one
 * line, the selector whole (`html`, the whole page, when it is empty) with each `]` as its CSS escape `\5d ` (the marker
 * line ends its selector at a `]`), the title with its double quotes made single and its `]` made `)`. `file` is the
 * artifact record's, never the page's: only its whitespace is made one line.
 */
export function artifactSource(
  artifact: { readonly id: string; readonly title: string; readonly file: string },
  selector: string,
): ArtifactSource {
  const path = oneLine(selector).replace(/\\?\]/gu, "\\5d ");
  return {
    file: oneLine(artifact.file),
    id: artifact.id,
    kind: "artifact",
    selector: path === "" ? "html" : path,
    title: oneLine(artifact.title).replaceAll('"', "'").replaceAll("]", ")"),
  };
}

/**
 * What a citation of an artifact says of the part it cites, for its caption: the last step of its selector without its
 * numbering (`div`, `#plans`), "whole page" for the root.
 */
export function partOf(source: ArtifactSource): string {
  const last = source.selector.split(" > ").at(-1) ?? "";
  return last === "html" ? chatText("wholePage") : last.replace(/:nth-of-type\(\d+\)$/u, "");
}

/** A citation waiting in the composer: `id` tells two of the same excerpt apart, so each row keeps its own state. */
export type PendingCitation = Citation & { readonly id: string; readonly queueKey?: string };

let pendingCount = 0;

/** `c` as the composer holds it, under an id no other pending citation has. */
export function toPending(c: Citation): PendingCitation {
  pendingCount += 1;
  return { ...c, id: `cite-${pendingCount}` };
}

/**
 * `pending` with `c` added at the end; a citation queued under the same `queueKey` as one already waiting replaces it,
 * in its place (lavish's rule for a question answered again before Send).
 */
export function withCited(
  pending: readonly PendingCitation[],
  c: Citation,
  queueKey?: string,
): PendingCitation[] {
  const next: PendingCitation = {
    ...toPending(c),
    ...(queueKey === undefined ? {} : { queueKey }),
  };
  const at = queueKey === undefined ? -1 : pending.findIndex((p) => p.queueKey === queueKey);
  return at === -1 ? [...pending, next] : pending.map((p, i) => (i === at ? next : p));
}

/** The author of what was sent to the session, as the marker names it: the session reads it as its user. */
export const USER = "user";

// i18n-ignore: wire marker read by the agent
const ASK = "What follows is about this excerpt; recall its context before answering.";
// i18n-ignore: wire marker read by the agent
const COMMENTED = "The ↳ lines under it are the user's comment on it.";
const MARKER =
  /^\[cite · from (.+?) · (\S+)(?: · (\S+))?\] What follows is about this excerpt; recall its context before answering\.( The ↳ lines under it are the user's comment on it\.)?$/u;
const NOTE_ASK =
  // i18n-ignore: wire marker read by the agent
  "What follows is a note the user keeps in mind (its command, links and end condition are listed under the text); act on it as written.";
const NOTE_MARKER =
  /^\[cite · note (\S+) · (\S+)\] What follows is a note the user keeps in mind \(its command, links and end condition are listed under the text\); act on it as written\.( The ↳ lines under it are the user's comment on it\.)?$/u;
const ITEM_ASK =
  // i18n-ignore: wire marker read by the agent
  "What follows is an item of the user's dashboard as they saw it (its facts are quoted); act on it as written.";
const ITEM_MARKER =
  /^\[cite · %(\S+) · (\S+)\] What follows is an item of the user's dashboard as they saw it \(its facts are quoted\); act on it as written\.( The ↳ lines under it are the user's comment on it\.)?$/u;
const ARTIFACT_MARKER =
  /^\[cite · artifact (art-[0-9a-z]+) · (.+?)\] What follows is about this part of the artifact "(.*?)" \((.*)\); open it before answering\.( The ↳ lines under it are the user's comment on it\.)?$/u;

function markerOf(source: CitationSource, commented: boolean): string {
  const tail = commented ? ` ${COMMENTED}` : "";
  if (isNoteSource(source)) {
    // i18n-ignore: wire marker read by the agent
    return `[cite · note ${source.id} · ${source.level}] ${NOTE_ASK}${tail}`;
  }
  if (isItemSource(source)) {
    return `[cite · %${source.ref} · ${source.what}] ${ITEM_ASK}${tail}`;
  }
  if (isArtifactSource(source)) {
    // i18n-ignore: wire marker read by the agent
    return `[cite · artifact ${source.id} · ${source.selector}] What follows is about this part of the artifact "${source.title}" (${source.file}); open it before answering.${tail}`;
  }
  const at = source.at === null ? "?" : new Date(source.at).toISOString();
  const key = source.key === null ? "" : ` · ${source.key}`;
  // i18n-ignore: wire marker read by the agent
  return `[cite · from ${source.author} · ${at}${key}] ${ASK}${tail}`;
}

/** The source a marker line names, and whether it announces a comment; null for a line that is no marker. */
function readMarker(line: string): { source: CitationSource; commented: boolean } | null {
  const artifact = ARTIFACT_MARKER.exec(line);
  if (artifact !== null) {
    return {
      commented: artifact[5] !== undefined,
      source: {
        file: artifact[4] ?? "",
        id: artifact[1] ?? "",
        kind: "artifact",
        selector: artifact[2] ?? "",
        title: artifact[3] ?? "",
      },
    };
  }
  const item = ITEM_MARKER.exec(line);
  if (item !== null) {
    return {
      commented: item[3] !== undefined,
      source: { kind: "item", ref: item[1] ?? "", what: item[2] ?? "" },
    };
  }
  const note = NOTE_MARKER.exec(line);
  if (note !== null) {
    return {
      commented: note[3] !== undefined,
      source: { id: note[1] ?? "", kind: "note", level: note[2] ?? "" },
    };
  }
  const chat = MARKER.exec(line);
  if (chat === null) {
    return null;
  }
  const when = chat[2] === "?" ? Number.NaN : Date.parse(chat[2] ?? "");
  return {
    commented: chat[4] !== undefined,
    source: { at: Number.isNaN(when) ? null : when, author: chat[1] ?? "", key: chat[3] ?? null },
  };
}

/** A citation's comment as sent: trimmed, empty when there is none. */
export function commentOf(c: Citation): string {
  return (c.comment ?? "").trim();
}

/** Every line of `text` under `mark` (`>` for the excerpt, `↳` for the comment); an empty line is the mark alone. */
function marked(text: string, mark: string): string[] {
  return text.split("\n").map((line) => (line === "" ? mark : `${mark} ${line}`));
}

/** The message as it is sent: each citation's block, then `body`; `body` alone without citations. */
export function formatCited(citations: readonly Citation[], body: string): string {
  const blocks = citations.map((c) => {
    const comment = commentOf(c);
    const remarks = comment === "" ? [] : marked(comment, "↳");
    return [markerOf(c.source, comment !== ""), ...marked(c.excerpt, ">"), ...remarks].join("\n");
  });
  return [...blocks, body].filter((part) => part !== "").join("\n\n");
}

/** The citations at the top of `text`, and the message after them; none for a message without. */
export function parseCited(text: string): { citations: Citation[]; body: string } {
  const lines = text.split("\n");
  const citations: Citation[] = [];
  let at = 0;
  while (at < lines.length) {
    const marker = readMarker(lines[at] ?? "");
    if (marker === null) {
      break;
    }
    const quoted: string[] = [];
    let next = at + 1;
    while (next < lines.length && (lines[next] === ">" || lines[next]?.startsWith("> "))) {
      quoted.push((lines[next] ?? "").slice(2));
      next += 1;
    }
    if (quoted.length === 0) {
      break;
    }
    // Only a marker that announces a comment has one: its `↳` lines follow the quote.
    const remarks: string[] = [];
    while (
      marker.commented &&
      next < lines.length &&
      (lines[next] === "↳" || lines[next]?.startsWith("↳ "))
    ) {
      remarks.push((lines[next] ?? "").slice(2));
      next += 1;
    }
    citations.push({
      excerpt: quoted.join("\n"),
      source: marker.source,
      ...(remarks.length === 0 ? {} : { comment: remarks.join("\n") }),
    });
    at = next;
    while (at < lines.length && lines[at] === "") {
      at += 1;
    }
  }
  return citations.length === 0
    ? { body: text, citations }
    : { body: lines.slice(at).join("\n"), citations };
}

/**
 * A cited message's own words, for one-line views: its body, else its comments, one per line. A message sent with
 * comments alone has an empty body.
 */
export function wordsOf(text: string): string {
  const { body, citations } = parseCited(text);
  return body.trim() === ""
    ? citations
        .map(commentOf)
        .filter((c) => c !== "")
        .join("\n")
    : body;
}

/** The chat page's composer, for whatever else on the page puts a citation in it. */
type ComposerApi = {
  /** Add `c` to the next message, and focus the box; a `queueKey` replaces an unsent citation queued under the same one. */
  readonly cite: (c: Citation, queueKey?: string) => void;
};

export const ComposerContext = createContext<ComposerApi>({ cite: () => undefined });

export function useComposer(): ComposerApi {
  return useContext(ComposerContext);
}
