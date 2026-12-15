import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useBriefPanel, workspaceSessions } from "@overlord/core/brief/useBriefPanel";
import type { OpenParam } from "@overlord/core/files/search";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { Section } from "@/components/panel/Section";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { NodeApprovals } from "@/features/chat/NodeApprovalCard";
import { UserApprovals } from "@/features/chat/UserApprovalCard";
import { useDock } from "@/features/dock/DockProvider";
import { NeedsYou } from "@/features/home/NeedsYou";
import { DonePins } from "./Done";
import { EMPTY } from "./MarkDone";
import { Pinned } from "./Pinned";
import { QuestionBand } from "./QuestionBand";
import { SweeperFace } from "./SweeperFace";

/**
 * What the Brief shows, in the dock's Brief tab: the main session's open questions first, then what else waits on the
 * owner (the sessions stopped or stalled, the other sessions' asks, the approvals still waiting: nothing waits over the
 * chat's composer, DESIGN.md rule one), then Keep in mind's list (every note and document still to do, a workspace
 * job's included) and, folded under it, what ended lately, while the workspace shows its pins. Answer and Open take the
 * ask dialog the other pages use, stepping through the main session's questions.
 */
function BriefBody({
  main,
  project,
  onFile,
}: {
  readonly main: string;
  readonly project: string;
  readonly onFile: (open: OpenParam) => void;
}) {
  const router = useRouter();
  const now = useNowEvery(AGE_STEP_MS);
  const brief = useBriefPanel(main, project);
  const failed = useQuery(snapshotQuery(project)).isError;
  if (brief === null) {
    // Null is "not read yet", and also a read that failed: only the first is a wait.
    return failed ? (
      <p className={EMPTY} role="alert">
        Couldn't read the brief.
      </p>
    ) : (
      <p className={EMPTY} role="status">
        Reading the brief…
      </p>
    );
  }
  const { asks, done, panel, pins, pinsOn, sweeping } = brief;
  const sessions = workspaceSessions(panel);
  return (
    <WorkspacePage
      asks={panel.asks}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      queue={asks}
      vocab={panel.vocab}
    >
      <QuestionBand asks={asks} main={main} now={now} />
      <NeedsYou className="" project={project} withoutAsksOf={main} />
      <div className="flex min-w-0 flex-col gap-3 empty:hidden">
        <UserApprovals project={project} sessions={sessions} />
        <NodeApprovals sessions={sessions} />
      </div>
      {pinsOn ? (
        <Section
          action={<SweeperFace sweeping={sweeping} />}
          count={pins?.length}
          title="Keep in mind"
        >
          {pins === null ? (
            <p className={EMPTY}>Can't read Keep in mind right now.</p>
          ) : (
            <Pinned now={now} onFile={onFile} pins={pins} sweeping={sweeping} />
          )}
          <DonePins now={now} pins={done} />
        </Section>
      ) : null}
    </WorkspacePage>
  );
}

/**
 * The dock's Brief tab: what the main session needs from the user and what they should keep in mind. It draws no second row
 * naming the main session: the user already talks to it in the chat, and a name with a chat button beside Keep in mind read
 * as if the list belonged to another session. The asks band, then Keep in mind; the count of open questions is the
 * tab's badge (`DockTabs`).
 */
export function BriefTab() {
  const { main, project, openFile } = useDock();
  const vocab = useBriefPanel(main ?? "", project)?.panel.vocab ?? NO_VOCAB;
  if (main === null) {
    return (
      <p className="p-4 text-sm text-muted-foreground">
        The Brief shows what the {word(vocab, "main-session")} needs from you once the{" "}
        {word(vocab, "workspace")} has one.
      </p>
    );
  }
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4">
      <BriefBody main={main} onFile={openFile} project={project} />
    </div>
  );
}
