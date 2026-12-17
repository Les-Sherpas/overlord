import { tagText } from "./tag.i18n";

export type StateTone = "ok" | "destructive" | "warn" | "outline";

type Toned = Exclude<StateTone, "outline">;

// A wait on another task or a pull request is no fault: it reads neutral. Blocked and stalled read warn, never red.
const TONE_BY_WORD: Readonly<Record<string, Toned>> = {
  aborted: "destructive",
  blocked: "warn",
  broken: "destructive",
  complete: "ok",
  completed: "ok",
  deployed: "ok",
  done: "ok",
  error: "destructive",
  failed: "destructive",
  failing: "destructive",
  finished: "ok",
  hold: "warn",
  idle: "warn",
  merged: "ok",
  paused: "warn",
  pending: "warn",
  queued: "warn",
  released: "ok",
  shipped: "ok",
  stuck: "warn",
};

/** A failure before a wait before a finish, so `ci failed` reads failed. */
const PRECEDENCE: readonly Toned[] = ["destructive", "warn", "ok"];

/** The two tags that name what they wait on (`watcher/state.rs` `waiting_on`). */
export const WAIT_TAGS: readonly string[] = ["blocked", "waiting"];

/** What a blocked state with no reason stored reads (a state written before the field): never a bare word. */
export function noReasonText(): string {
  return tagText("noReason");
}

/**
 * A watcher's state tag's tone from its words (`watcher/state.rs` `is_tag`: one or two lowercase words, hyphens allowed);
 * any other tag, or an old free-text state, is neutral.
 */
export function stateTone(tag: string): StateTone {
  const tones = tag
    .toLowerCase()
    .split(/[\s-]+/u)
    .flatMap((w) => (Object.hasOwn(TONE_BY_WORD, w) ? [TONE_BY_WORD[w]] : []));
  return PRECEDENCE.find((t) => tones.includes(t)) ?? "outline";
}

/**
 * The reason a ticket's state gives for not progressing, drawn under its chip: its `waiting_on` for a `waiting` or
 * `blocked` tag (a blocked one with none stored reads `noReasonText()`), "" for any other tag.
 */
export function waitReason(tag: string, reason: string | undefined): string {
  if (!WAIT_TAGS.includes(tag)) {
    return "";
  }
  const text = (reason ?? "").trim();
  return text === "" && tag === "blocked" ? noReasonText() : text;
}

/**
 * A state as a live change compares it: its tag, whether it is held, its reason. The chip draws the first two and keeps
 * the one it replaced; a reason-only change still counts (the row marks it), though the chip stays put.
 */
export type StateShape = {
  readonly tag: string | undefined;
  readonly held: boolean;
  readonly reason: string | undefined;
};

export function sameShape(a: StateShape, b: StateShape): boolean {
  return a.tag === b.tag && a.held === b.held && a.reason === b.reason;
}

/** The tone a row tints in when this state arrives: a held state reads grey, as its chip does. */
export function shapeTone(shape: StateShape): StateTone {
  return shape.held || shape.tag === undefined ? "outline" : stateTone(shape.tag);
}
