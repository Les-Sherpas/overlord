import { AgentCounts } from "@/features/agentCounts/AgentCounts";
import { ProcessCount } from "@/features/processes/ProcessCount";
import { ContextMeter } from "@/features/usage/ContextMeter";
import { Usage } from "@/features/usage/Usage";
import { Footer } from "./Footer";

/**
 * The footer strip across the whole window, under the rail and the page, always drawn from `md` up so the floor never
 * moves: overlordd's state and version (opening its menu) at the left, then at the right every workspace's session,
 * agent and subagent counts, the subscription usage, the context of `session` (the open chat's, else the main
 * session's) and the processing queue. 28px with its rule, on the
 * sidebar surface; every cell is one line ending in an ellipsis. `project` is null while the workspace is unknown:
 * overlordd's cell alone, the rest needs a workspace. A phone has no strip: its parts sit at the foot of the rail's
 * sheet, and the context in the chat's composer. The strip hides at the tab bar's own CSS breakpoint, so across a
 * resize the two never stand together while the shell's media query catches up and unmounts it.
 */
export function StatusStrip({
  project,
  session,
  onSettings,
}: {
  readonly project: string | null;
  readonly session: string | null;
  readonly onSettings: () => void;
}) {
  // A statusline: cells ruled apart, the first one (overlordd, the "mode") on the accent fill like a terminal's.
  return (
    <footer className="box-border flex h-7 w-full shrink-0 items-stretch overflow-hidden border-t bg-sidebar pr-2 text-xs text-muted-foreground max-md:hidden [&>*+*]:border-l [&>*+*]:border-border-faint [&>*:first-child]:bg-accent [&>*:first-child]:px-4 [&>*:first-child]:text-accent-foreground">
      <Footer onSettings={onSettings} />
      <span className="min-w-0 flex-1 border-l-0!" />
      {project === null ? null : (
        <>
          <AgentCounts project={project} />
          <Usage project={project} />
          {session === null ? null : <ContextMeter project={project} session={session} />}
          <ProcessCount project={project} />
        </>
      )}
    </footer>
  );
}
