import type { TranscriptEntry } from "@overlord/api/events";

/** A message a session sent another agent over omp's IRC, by the pid of the omp it went to. */
export type IrcSent = NonNullable<TranscriptEntry["sent"]>;

/** The pid an `agent://<pid>` address names: null for any other path, a subagent's (`agent://<pid>/<id>`) included. */
export function agentPid(path: unknown): number | null {
  const pid = typeof path === "string" ? /^agent:\/\/(\d+)$/u.exec(path)?.[1] : undefined;
  return pid === undefined ? null : Number(pid);
}

/**
 * The message a `write` call sent another agent, from the call's own arguments (its `path` the `agent://<pid>` it
 * addressed, its `content` the words): null for any other call, or one with no words. The server derives the same for a
 * persisted entry (`TranscriptEntry.sent`); this is the live call's.
 */
export function ircSentOf(name: string, args: unknown): IrcSent | null {
  if (name !== "write" || typeof args !== "object" || args === null) {
    return null;
  }
  const pid = "path" in args ? agentPid(args.path) : null;
  const text = "content" in args ? args.content : undefined;
  return pid !== null && typeof text === "string" && text.trim() !== "" ? { pid, text } : null;
}
