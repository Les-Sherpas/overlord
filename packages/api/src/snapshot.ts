/**
 * `/api/snapshot`: the panel read and the host's alerts, typed by the OpenAPI contract and validated whole by the
 * generated client. The page reads the answer as it is (`Snapshot`); this file holds the snapshot's one query and the
 * few facts the contract leaves to the client.
 */
import { queryOptions } from "@tanstack/react-query";
import { getApiSnapshotQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiSnapshot } from "./client/sdk.gen";
import type { Snapshot, StandingSession, StatusSession } from "./client/types.gen";
import { sdkQuery } from "./query";

const readSnapshot = sdkQuery(getApiSnapshot, getApiSnapshotQueryKey);

/**
 * How long a read stays fresh for a route's loader and the page or card that mounts after it, so a navigation asks
 * overlordd once; the shell's change stream (`useChangeStream`) makes it stale whenever overlordd says it changed.
 */
export const LOADER_FRESH_MS = 2_000;

/**
 * The snapshot's one query: every page, the shell and a chat read the same payload under the same key, a route's loader
 * warms it, a mutation invalidates it through `snapshotQuery(project).queryKey`, and so does the change stream's
 * `snapshot` topic. It carries no poll.
 */
export function snapshotQuery(project: string) {
  return queryOptions({ ...readSnapshot({ query: { project } }), staleTime: LOADER_FRESH_MS });
}

/** The sessions of `status` that tickets go to: every one but the orchestrator, which no ticket is dispatched to. */
export function workSessions(status: Snapshot["status"]): StatusSession[] {
  return (status?.sessions ?? []).filter((s) => s.profile !== "orchestrator");
}

/** The standing role's sessions of `status`: the orchestrator. */
export function standingSessions(status: Snapshot["status"]): StandingSession[] {
  return (status?.sessions ?? []).filter((s): s is StandingSession => s.profile === "orchestrator");
}

/**
 * Whether a flagged section is on. `fallback` is what an absent flag reads as: on for the section-visibility
 * preferences, which overlord reads as on until a row says off; off for an experimental flag, whose default is off, so
 * a snapshot from a daemon that does not carry it yet hides what it covers.
 */
export function shown(snapshot: Snapshot, flag: string, fallback = true): boolean {
  return snapshot.sections[flag] ?? fallback;
}
