import type { TranscriptEntry } from "@overlord/api/events";

/**
 * A message a session sent another agent over omp's IRC: by the pid of the omp it went to (`agent://<pid>`, an entry's
 * `sent`), or by the name it was addressed with (`agent://<name>`, an entry's `sent_named`).
 */
export type IrcSent =
  | NonNullable<TranscriptEntry["sent"]>
  | NonNullable<TranscriptEntry["sent_named"]>;

/** Whom an IRC message went to: the pid of an omp, or an agent's name as the sender wrote it. */
export type IrcTo = { readonly pid: number } | { readonly name: string };

/** A name as an `agent://` address writes it: a letter, then letters, digits, `_`, `-` or `.` (a nested subagent's id). */
const AGENT_NAME = /^[A-Za-z][\w.-]*$/u;

/**
 * The recipient an `agent://<pid>` or `agent://<name>` address names: null for any other path, a subagent of another
 * omp (`agent://<pid>/<id>`), an agent's controls (`agent://<id>/model`) and the peer list (`agent://peers`) included.
 */
export function agentAddress(path: unknown): IrcTo | null {
  if (typeof path !== "string" || !path.startsWith("agent://")) {
    return null;
  }
  const to = path.slice("agent://".length);
  if (/^\d+$/u.test(to)) {
    return { pid: Number(to) };
  }
  return AGENT_NAME.test(to) && to !== "peers" ? { name: to } : null;
}

/**
 * The message a `write` call sent another agent, from the call's own arguments (its `path` the `agent://` address it
 * addressed, its `content` the words): null for any other call, or one with no words. The server derives the same for a
 * persisted entry (`TranscriptEntry.sent`); this is the live call's.
 */
export function ircSentOf(name: string, args: unknown): IrcSent | null {
  if (name !== "write" || typeof args !== "object" || args === null) {
    return null;
  }
  const to = "path" in args ? agentAddress(args.path) : null;
  const text = "content" in args ? args.content : undefined;
  return to !== null && typeof text === "string" && text.trim() !== "" ? { ...to, text } : null;
}
