import type { Snapshot } from "@overlord/api/client/types.gen";
import type { PanelLink } from "@overlord/core/panel/context";
import { capitalise } from "@overlord/core/text";
import { word } from "@overlord/core/vocab";
import { downSessions, stoppedRemedy, stoppedWhy } from "@overlord/core/workspace/alerts";
import { useRouter } from "@tanstack/react-router";
import { TriangleAlertIcon } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { AskMain } from "@/features/workspace/Alerts";
import { WorkspacePage } from "@/features/workspace/Page";

/**
 * A stopped session's chat says what the Sessions panel's banner and the home's strip say: why it stopped, what that means, and the
 * one remedy, asking the main session to restart it. The main session cannot be asked to restart itself: its remedy is the Terminal's
 * `overlord restart`. `panel` undefined: the snapshot is not read yet, so the reason is the process's alone.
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
  return (
    <WorkspacePage
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={vocab}
    >
      <Alert variant="warn">
        <TriangleAlertIcon />
        <AlertTitle>{session} stopped</AlertTitle>
        <AlertDescription className="flex basis-full flex-wrap items-center gap-x-2 gap-y-1 [&_p:not(:last-child)]:mb-0">
          <p>
            {capitalise(stoppedWhy(how))}.
            {main === session ? (
              <>
                {" "}
                From the Terminal,{" "}
                <code className="font-mono">overlord restart --model &lt;model&gt;</code> starts the{" "}
                {word(vocab, "main-session")} on a fresh session.
              </>
            ) : null}
          </p>
          {main === null || main === session ? null : (
            <AskMain main={main} remedy={stoppedRemedy([session], how)} />
          )}
        </AlertDescription>
      </Alert>
    </WorkspacePage>
  );
}
