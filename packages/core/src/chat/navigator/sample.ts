/** A conversation to draw the navigator over, in its stories and tests: one of every kind, and a long one. */
import type { TranscriptEntry } from "@overlord/api/events";
import { drawnRows, groupRows, initial, turnsOf } from "../fold";
import { type Outline, outlineOf } from "./entries";

const AT = Date.parse("2026-12-01T09:00:00Z");

let tick = 0;
function entry(role: TranscriptEntry["role"], text: string, over: Partial<TranscriptEntry> = {}) {
  tick += 1;
  const at = AT + tick * 60_000;
  return {
    at,
    id: `e${tick}`,
    key: `${role}:${at}`,
    role,
    text,
    ts: null,
    ...over,
  } satisfies TranscriptEntry;
}

/** A session that touches every kind of line. */
export function sampleEntries(): TranscriptEntry[] {
  tick = 0;
  return [
    entry("assistant", "Ready. The brief is read; tell me what to do first."),
    entry("user", "Can we have a table of contents of the conversation? Colours by kind, please."),
    entry("assistant", "Reading the chat page and its settings before I plan anything."),
    entry(
      "assistant",
      "QUESTION: titles by heuristics or by a model? Heuristics are instant, a model reads better.",
    ),
    entry("user", "A model. Keep the heuristic as the fallback."),
    entry(
      "assistant",
      "Decision: titles come from a cheap model, cached, with the first sentence until they land.",
    ),
    entry("assistant", "The gutter measures 312 px at 1440; the contents column fits."),
    entry("assistant", "Error: the gate failed on clippy in titles.rs, fixing it now."),
    entry("user", "Is the minimap done?"),
    entry("assistant", "Merged: the navigator is in the queue, review pending."),
    entry("assistant", "USER: the navigator is up for your approval, screenshots attached."),
  ];
}

/** `count` sections of a question, a few replies and now and then a decision or a problem. */
export function longEntries(count: number): TranscriptEntry[] {
  tick = 0;
  const out: TranscriptEntry[] = [];
  for (let i = 0; i < count; i++) {
    out.push(entry("user", `Question ${i}: how does part ${i} of the pipeline behave under load?`));
    out.push(
      entry(
        "assistant",
        `Part ${i} reads the queue, then writes the batch.\n\nThe next step follows.`,
      ),
    );
    if (i % 7 === 3) {
      out.push(entry("assistant", `Decision: keep part ${i} as it is.`));
    }
    if (i % 11 === 5) {
      out.push(entry("assistant", `Error: part ${i} timed out.`));
    }
  }
  return out;
}

/** The turns the transcript draws for `entries`. */
export function turnsOfEntries(entries: readonly TranscriptEntry[]) {
  return turnsOf(groupRows(drawnRows(initial(entries)), false));
}

export function outlineOfEntries(entries: readonly TranscriptEntry[]): Outline {
  return outlineOf(turnsOfEntries(entries), () => false);
}
