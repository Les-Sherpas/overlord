import { preflightQuery } from "@overlord/api/setup/query";
import { useCreatingWorkspace } from "@overlord/api/setup/writes";
import { workspacesQuery } from "@overlord/api/shell/query";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { Outcome } from "./steps";

/** An outcome with the key it was for: the page stays mounted when the search changes to another key. */
type KeyedOutcome = { readonly project: string; readonly outcome: Outcome };

/**
 * The setup page's reads and what it shows: the workspaces (`exists`: whether `project` has one), the host check while
 * it has none, a create that stopped partway (`outcome`, kept per project). A create that worked keeps the form until
 * the chat opens (`creating`); a project with a workspace otherwise opens the way on (`configure`).
 */
export function useSetupPage(project: string) {
  const workspaces = useQuery(workspacesQuery);
  const exists = workspaces.data?.some((r) => r.key === project);
  // A project with a workspace shows what follows the form, which needs no host probe.
  const check = useQuery({ ...preflightQuery, enabled: exists === false });
  const [kept, setKept] = useState<KeyedOutcome | null>(null);
  const creating = useCreatingWorkspace();
  return {
    check,
    configure: exists === true && !creating,
    creating,
    exists,
    keepOutcome: (outcome: Outcome) => setKept({ outcome, project }),
    outcome: kept?.project === project ? kept.outcome : null,
    workspaces,
  };
}
