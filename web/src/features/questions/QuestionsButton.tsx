import { Popover } from "@base-ui/react/popover";
import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuestionsWaiting } from "@overlord/core/questions/useQuestionsWaiting";
import { workspaceSessions } from "@overlord/core/questions/waiting";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { cn } from "cn";
import { CircleQuestionMarkIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { SHEET_BACKDROP, SHEET_POPUP, SHEET_POSITION } from "@/components/ui/phone-sheet";
import { useIsMobile } from "@/components/ui/use-mobile";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { QuestionsList } from "./QuestionsList";
import { questionsText } from "./questions.i18n";

/** The list's popup at the desk: elevation 2, its own scroll under a height cap. */
const DESK_POPUP =
  "z-overlay flex max-h-[min(32rem,var(--available-height))] w-96 max-w-[calc(100vw-2rem)] origin-(--transform-origin) flex-col overflow-y-auto rounded-lg bg-popover text-sm text-popover-foreground shadow-md ring-1 ring-foreground/10 outline-hidden duration-100 data-open:animate-in data-open:fade-in-0 data-closed:animate-out data-closed:fade-out-0";

/**
 * The page head's Questions button, drawn by `PageHeader` at its outer edge on every page: a question mark and the
 * count of what waits on the owner (every open ask, every approval still waiting), on the warn triplet while any waits,
 * quiet and without a count at none. It opens the list the asks and approvals are answered from, a dropdown under it, a
 * sheet from the bottom edge on a phone. Nothing outside the shell has a dock, so nothing is drawn there.
 */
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
  const phone = useIsMobile();
  const now = useNowEvery(AGE_STEP_MS);
  const waiting = useQuestionsWaiting(project, main);
  const panel = useQuery(snapshotQuery(project)).data;
  const [open, setOpen] = useState(false);
  const had = useRef(0);
  const count = waiting?.count ?? 0;
  // The list closes as the last item resolves: nothing is left in it to act on.
  useEffect(() => {
    if (open && had.current > 0 && count === 0) {
      setOpen(false);
    }
    had.current = count;
  }, [count, open]);
  if (waiting === null || panel === undefined) {
    return null;
  }
  const warn = count > 0;
  return (
    <WorkspacePage
      asks={panel.asks}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      queue={waiting.asks}
      vocab={waiting.vocab}
    >
      <Popover.Root onOpenChange={setOpen} open={open}>
        <Popover.Trigger
          render={
            <Button
              aria-label={
                warn
                  ? questionsText("waiting", { count, items: waiting.label })
                  : questionsText("questions")
              }
              className={cn(
                "shrink-0",
                warn
                  ? "border-warn-border bg-warn-soft text-warn hover:border-warn-border hover:bg-warn-border/50 hover:text-warn aria-expanded:bg-warn-border/50 aria-expanded:text-warn"
                  : "text-muted-foreground",
              )}
              // i18n-ignore: button sizes
              size={warn ? "header" : "icon-header"}
              title={questionsText("questions")}
              variant="outline"
            />
          }
        >
          <CircleQuestionMarkIcon aria-hidden="true" />
          {warn ? <Count value={count} /> : null}
        </Popover.Trigger>
        <Popover.Portal>
          {phone ? <Popover.Backdrop className={SHEET_BACKDROP} /> : null}
          <Popover.Positioner
            className="isolate z-overlay outline-none"
            {...(phone ? SHEET_POSITION : { align: "end", side: "bottom", sideOffset: 4 })}
          >
            <Popover.Popup
              aria-label={questionsText("questions")}
              className={cn(DESK_POPUP, phone && SHEET_POPUP, phone && "overflow-y-auto")}
            >
              {phone ? (
                <Popover.Title className="px-3 pt-2 pb-1 text-sm font-semibold">
                  {questionsText("questions")}
                </Popover.Title>
              ) : null}
              <QuestionsList
                main={main}
                now={now}
                onAnswer={() => setOpen(false)}
                project={project}
                sessions={workspaceSessions(panel)}
                vocab={waiting.vocab}
                waiting={waiting}
              />
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    </WorkspacePage>
  );
}
