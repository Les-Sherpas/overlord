/**
 * `$` task references: what the composer offers after a `$`, how a chosen ticket is labelled in the composer (where
 * `chips.ts` tracks it as a chip), and the plain text the session receives, `[task C · <slug> · <title>]`, which the
 * transcript parses back into a chip. Plain text so steering, the queue, the session file and the terminal carry it,
 * and the main session acts on it with `overlord subject show --slug <slug>`.
 */
import type { TableTicket } from "@overlord/api/client/types.gen";

/** A subject as its `[task …]` reference names it. */
export type TaskRef = { readonly id: string; readonly slug: string; readonly title: string };

/** A ticket as a chip names it: a reference's, or a snapshot ticket's, whose id is null from before ids. */
export type ChipTask = Omit<TaskRef, "id"> & { readonly id: string | null };

/** What the composer shows for a reference: the ticket's title, then its id. */
export function refLabel(task: TaskRef): string {
  return `${task.title} #${task.id}`;
}

/** The title as the wire carries it: one line, no `]` (which would end the reference early). */
function wireTitle(title: string): string {
  return title.replace(/\s+/gu, " ").replaceAll("]", ")").trim();
}

/** The text the session receives for a reference. */
export function formatTaskRef(task: TaskRef): string {
  return `[task ${task.id} · ${task.slug} · ${wireTitle(task.title)}]`;
}

/** A ticket id is base64url (`crates/overlord-core/src/ids.rs`), `-` and `_` included. */
const WIRE = /\[task ([0-9A-Za-z_-]+) · ([a-z0-9][a-z0-9-]*) · ([^\]\n]+)\]/gu;

type TextPart = { readonly text: string } | { readonly task: TaskRef };

/** A sent message's text split into its words and the references in it, in order. */
export function parseTaskRefs(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let at = 0;
  for (const m of text.matchAll(WIRE)) {
    const [whole, id = "", slug = "", title = ""] = m;
    if (m.index > at) {
      parts.push({ text: text.slice(at, m.index) });
    }
    parts.push({ task: { id, slug, title } });
    at = m.index + whole.length;
  }
  if (at < text.length) {
    parts.push({ text: text.slice(at) });
  }
  return parts;
}

/** A sent message's text with each reference as its label: for one-line views (the queue, the rewind list). */
export function plainTaskRefs(text: string): string {
  return parseTaskRefs(text)
    .map((p) => ("task" in p ? refLabel(p.task) : p.text))
    .join("");
}

/** The most tickets the `$` completion lists. */
const MAX_TASKS = 50;

/** A ticket a `[task …]` reference can name: one with an id (a row from before ids has none). */
type IdSubject = TableTicket & { readonly id: string };

/**
 * The tickets for `query`, best first: an exact id, then an id differing only in case, then ids starting with it, then
 * tickets whose slug or title has a word starting with each word typed. Within a rank, open tickets before closed
 * ones, then the most recently moved first (closed, else created). A ticket without an id has no reference to offer.
 */
export function matchSubjects(subjects: readonly TableTicket[], query: string): IdSubject[] {
  const q = query.trim();
  const lower = q.toLowerCase();
  const words = lower.split(/[\s-]+/u).filter((w) => w !== "");
  const rank = (s: IdSubject): number => {
    if (q === "") {
      return 0;
    }
    if (s.id === q) {
      return 0;
    }
    if (s.id.toLowerCase() === lower) {
      return 1;
    }
    if (s.id.toLowerCase().startsWith(lower)) {
      return 2;
    }
    const own = `${s.slug} ${s.title}`.toLowerCase().split(/[^\p{L}\p{N}]+/u);
    return words.every((w) => own.some((o) => o.startsWith(w))) ? 3 : -1;
  };
  const moved = (s: TableTicket): number => Date.parse(s.closed ?? s.created ?? "") || 0;
  return subjects
    .filter((s): s is IdSubject => s.id !== null)
    .map((s) => ({ rank: rank(s), s }))
    .filter((r) => r.rank >= 0)
    .sort(
      (a, b) =>
        a.rank - b.rank ||
        Number(a.s.closed !== null) - Number(b.s.closed !== null) ||
        moved(b.s) - moved(a.s),
    )
    .slice(0, MAX_TASKS)
    .map((r) => r.s);
}
