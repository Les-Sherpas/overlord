import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuestionsWaiting } from "@overlord/core/questions/useQuestionsWaiting";
import { workspaceSessions } from "@overlord/core/questions/waiting";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { CircleQuestionMarkIcon } from "lucide-react";
import { useRef } from "react";
import { HeaderMenuButton } from "@/components/organisms/HeaderMenuButton";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { QuestionsList } from "./QuestionsList";
import { setQuestionsOpen, useQuestionsMenu } from "./questionsMenu";

/**
 * The page head's Questions button, drawn by `PageHeader` at its outer edge on every page: a question mark and the
 * count of what waits on the owner (every open ask, every approval still waiting), on the warn triplet while any waits,
 * quiet and without a count at none. It opens the list the asks and approvals are answered from, a dropdown under it, a
 * sheet from the bottom edge on a phone: the one place an ask is answered, every other place opens it at its ask
 * (`openQuestionsAt`). Nothing outside the shell has a dock, so nothing is drawn there.
 */
/** The first control of the row the list was opened at, for the popup's first focus; none: the popup's own default. */
function pointedControl(popup: HTMLElement | null): HTMLElement | null {
  return (
    popup?.querySelector<HTMLElement>(
      "[data-pointed] :is(button, input, select, textarea):not(:disabled)",
    ) ?? null
  );
}

export function QuestionsButton() {
  const dock = useDockOrNull();
  return dock === null ? null : <QuestionsMenu main={dock.main} project={dock.project} />;
}

function QuestionsMenu({
  main,
  project,
}: {
  readonly main: string | null;
  readonly project: string;
}) {
  const router = useRouter();
  const now = useNowEvery(AGE_STEP_MS);
  const waiting = useQuestionsWaiting(project, main);
  const panel = useQuery(snapshotQuery(project)).data;
  const { open, ask: pointed } = useQuestionsMenu();
  const popup = useRef<HTMLDivElement>(null);
  const count = waiting?.count ?? 0;
  if (waiting === null || panel === undefined) {
    return null;
  }
  return (
    <WorkspacePage
      asks={panel.asks}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={waiting.vocab}
    >
      <HeaderMenuButton
        count={count}
        icon={<CircleQuestionMarkIcon aria-hidden="true" />}
        initialFocus={() => pointedControl(popup.current) ?? true}
        label={count > 0 ? `${count} ${waiting.label} waiting on you` : "Questions"}
        onOpenChange={setQuestionsOpen}
        open={open}
        popupRef={popup}
        title="Questions"
      >
        <QuestionsList
          main={main}
          now={now}
          pointed={pointed}
          project={project}
          sessions={workspaceSessions(panel)}
          vocab={waiting.vocab}
          waiting={waiting}
        />
      </HeaderMenuButton>
    </WorkspacePage>
  );
}
