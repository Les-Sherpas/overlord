import { deleteApiTerminalsById, postApiTerminals } from "../client/sdk.gen";
import type { TerminalCommand, TerminalOpenBody, TerminalOpened } from "../client/types.gen";

export type { TerminalCommand };

/** Where a terminal opens: a ticket's worktree, a session's, or (neither) the workspace's home. */
export type TerminalPlace = Pick<TerminalOpenBody, "ticket" | "session">;

/**
 * Starts the user's login shell at `place`, running `command` first when given (omp's login, omp itself, or the place's
 * session resumed: overlordd builds the argv); throws overlordd's refusal (not the user's session, no directory…).
 */
export async function openTerminal(
  project: string,
  place: TerminalPlace,
  size: { readonly cols: number; readonly rows: number },
  command?: TerminalCommand,
): Promise<TerminalOpened> {
  const body: TerminalOpenBody = {
    project,
    ...place,
    cols: size.cols,
    rows: size.rows,
    ...(command === undefined ? {} : { command }),
  };
  return (await postApiTerminals({ body, throwOnError: true })).data;
}

/** Ends terminal `id`'s shell; one that already ended (404) is no failure, any other refusal throws. */
export async function closeTerminal(id: string): Promise<void> {
  const { error, response } = await deleteApiTerminalsById({ path: { id } });
  if (error !== undefined && response?.status !== 404) {
    throw error;
  }
}

/** The path of terminal `id`'s WebSocket, under the API's base. */
export function terminalSocketPath(id: string): string {
  return `/api/terminals/${encodeURIComponent(id)}/socket`;
}
