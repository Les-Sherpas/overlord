import type { Snapshot } from "@overlord/api/client/types.gen";
import type { PanelLink } from "@overlord/core/panel/context";
import { capitalise } from "@overlord/core/text";
import { word } from "@overlord/core/vocab";
import { downSessions, stoppedRemedy, stoppedWhy } from "@overlord/core/workspace/alerts";
import { useRouter } from "@tanstack/react-router";
import { cn } from "cn";
import { TriangleAlertIcon } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/atoms/Alert";
import { AskMain } from "@/features/workspace/Alerts";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";

/**
 * A stopped worker can ask the main session for a restart. A stopped main session needs a restart on its existing
 * conversation. Without the snapshot we cannot identify the main session, so only show the reason.
 */
export function Stopped({
  session,
  project,
  panel,
}: {
  readonly session: string;
  readonly project: string;
  readonly panel: Snapshot | undefined;
}) {
  const router = useRouter();
  const vocab = panel?.vocab ?? {};
  const main = panel?.table.workspace.main ?? null;
  const how = panel !== undefined && downSessions(panel).has(session) ? "ended" : "not-running";
  // A session the main session can be asked to restart: its remedy is the one thing the alert shows on a phone.
  const isMain = main === session;
  const askable = main !== null && !isMain;
  return (
    <WorkspacePage
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={vocab}
    >
      {/* On a phone the worker's remedy stays visible; its reason is also in the state badge. */}
      <Alert variant="warn">
        <TriangleAlertIcon />
        <AlertTitle>{session} stopped</AlertTitle>
        <AlertDescription
          className={cn(
            "flex basis-full flex-wrap items-center gap-x-2 gap-y-1 [&_p:not(:last-child)]:mb-0",
            askable && "max-md:ml-auto max-md:basis-auto",
          )}
        >
          <p className="max-md:sr-only">{capitalise(stoppedWhy(how))}.</p>
          {isMain ? (
            <p>
              If the model is unavailable, choose an available one in Settings → Roles →{" "}
              {capitalise(word(vocab, "main-session"))} → Model. To resume this conversation, run{" "}
              <code className="font-mono">overlord main restart</code> from the workspace directory
              on the Overlord host.
            </p>
          ) : askable ? (
            <AskMain main={main} remedy={stoppedRemedy([session], how)} />
          ) : null}
        </AlertDescription>
      </Alert>
    </WorkspacePage>
  );
}
