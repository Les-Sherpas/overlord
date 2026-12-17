import { messageOf } from "@overlord/api/errors";
import { openTerminal, type TerminalPlace } from "@overlord/api/terminal/terminal";
import { useCallback } from "react";
import { useDockTerminalsOrNull } from "@/features/dock/DockProvider";
import { postFailure } from "@/lib/notify";
import { terminalText } from "./terminal.i18n";

/** A first window for the shell; the tab fits it to its size as soon as it attaches. */
const FIRST_SIZE = { cols: 100, rows: 30 } as const;

/**
 * Opens the user's shell at `place` in a new dock tab: a ticket's worktree, a session's, or (neither named) the
 * workspace's home. A refusal (no directory, too many open) is said in a notice; nothing opens.
 */
export function useOpenTerminal(project: string): (place: TerminalPlace) => Promise<void> {
  // Outside the shell (a story, a test of one control) there is no dock to show a terminal in.
  const terminals = useDockTerminalsOrNull() ?? undefined;
  return useCallback(
    async (place: TerminalPlace) => {
      if (terminals === undefined) {
        return;
      }
      try {
        const opened = await openTerminal(project, place, FIRST_SIZE);
        terminals.open(opened.id, opened.title);
      } catch (error) {
        postFailure(terminalText("openFailed"), messageOf(error), {
          area: terminalText("actionsArea"),
        });
      }
    },
    [project, terminals],
  );
}
