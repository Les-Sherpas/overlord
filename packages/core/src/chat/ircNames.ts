import { sessionsQuery } from "@overlord/api/shell/query";
import { useQuery } from "@tanstack/react-query";
import { createContext, useMemo } from "react";
import type { IrcTo } from "./irc";

/**
 * How a chat's IRC lines name their two ends: `self`, the session whose chat it is, and the workspace's sessions by the
 * pid of their running omp, the `agent://<pid>` a session's `write` reaches.
 */
export type IrcNames = {
  readonly self: string;
  readonly pids: ReadonlyMap<number, string>;
};

/** Outside a chat (a lone story or test): the session is "me" and no pid has a name. */
export const IrcNamesContext = createContext<IrcNames>({ self: "me", pids: new Map() });

/** Each running session of `sessions` by its omp's pid; a stopped one has none. */
export function pidNames(
  sessions: readonly { readonly session: string; readonly pid: number | null }[],
): ReadonlyMap<number, string> {
  const names = new Map<number, string>();
  for (const { pid, session } of sessions) {
    if (pid !== null) {
      names.set(pid, session);
    }
  }
  return names;
}

/** The session holding `pid`, by name; `agent <pid>` when no session of the workspace holds it now. */
export function peerOf(pid: number, names: IrcNames): string {
  return names.pids.get(pid) ?? `agent ${pid}`;
}

/** Whom a message went to, by name: the session holding its pid (`peerOf`), else the name it was addressed with. */
export function recipientOf(to: IrcTo, names: IrcNames): string {
  return "pid" in to ? peerOf(to.pid, names) : to.name;
}

/** The IRC names of `session`'s chat in workspace `project`, the pids from the workspace's sessions read. */
export function useIrcNames(session: string, project: string): IrcNames {
  const sessions = useQuery(sessionsQuery(project)).data;
  return useMemo(() => ({ self: session, pids: pidNames(sessions ?? []) }), [session, sessions]);
}
