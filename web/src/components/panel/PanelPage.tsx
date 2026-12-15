import type { AskJson } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { dropSettledDrafts } from "@overlord/core/asks/drafts";
import { waitingAfter } from "@overlord/core/asks/reply";
import type { Act } from "@overlord/core/panel/actions";
import { Ctx, type PanelLink, type Prompt } from "@overlord/core/panel/context";
import { taskOfSession } from "@overlord/core/sessions/taskOfSession";
import { useQuery } from "@tanstack/react-query";
import { type ComponentType, type ReactNode, useEffect, useState } from "react";
import { usePanelActions } from "./actions";
import { PromptDialog } from "./PromptDialog";

const NO_ASKS: readonly AskJson[] = [];

/** What the page hands the ask dialog it draws: the ask, the queue's state and the page's handlers. */
export type PanelAskDialogProps = {
  readonly ask: AskJson;
  readonly settled: boolean;
  readonly more: number;
  readonly task: string | null;
  readonly onClose: () => void;
  readonly onDone: () => void;
  readonly onNext: () => void;
  readonly act: (a: Act) => void;
};

/**
 * What every workspace list page shares: the context its rows and sections read (the workspace's words, the actions
 * and their toasts, links to other pages), the prompt dialog an action asks through, and the ask dialog. Any of `asks`
 * can be answered (a ticket's menu opens its session's); once a reply is taken the dialog moves on to the next of
 * `queue`, the asks the page lists as the user's, and with none left puts focus on the page's heading (the answered ask's
 * row, the dialog's trigger, leaves with the next snapshot). A page given `asks` also forgets the drafts of asks
 * settled since. The dialog names the task the asking session runs, read from the snapshot the shell keeps. `askDialog`
 * draws the ask dialog: the asks feature supplies it, as `WorkspacePage`.
 */
export function PanelPage({
  project,
  vocab,
  asks,
  queue = asks ?? NO_ASKS,
  open,
  hrefOf,
  askDialog: AskDialog,
  children,
}: {
  readonly project: string;
  readonly vocab: Vocab;
  /** Every ask the snapshot holds, on a page that lists them: an ask missing from it is answered already. */
  readonly asks?: readonly AskJson[];
  readonly queue?: readonly AskJson[];
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly askDialog: ComponentType<PanelAskDialogProps>;
  readonly children: ReactNode;
}) {
  const act = usePanelActions(project);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [asking, setAsking] = useState<AskJson | null>(null);
  // The snapshot the shell keeps fresh, read from the cache, never fetched here: without one the task goes unnamed.
  const task = useQuery({
    ...snapshotQuery(project),
    enabled: false,
    select: (snapshot) =>
      asking === null ? null : (taskOfSession(snapshot, asking.session)?.title ?? null),
  }).data;
  // Asks this page's dialog replied to: the next snapshot drops them, but until then they neither count nor come next.
  const [replied, setReplied] = useState<readonly number[]>([]);
  const waiting =
    asking === null
      ? []
      : waitingAfter(
          queue.filter((a) => !replied.includes(a.id)),
          asking.id,
        );
  useEffect(() => {
    if (asks !== undefined) {
      dropSettledDrafts(project, asks);
      // The snapshot dropped these replies: they no longer need remembering.
      setReplied((was) => {
        const kept = was.filter((id) => asks.some((a) => a.id === id));
        return kept.length === was.length ? was : kept;
      });
    }
  }, [project, asks]);
  return (
    <Ctx value={{ act, answer: setAsking, hrefOf, open, project, prompt: setPrompt, vocab }}>
      {children}
      {prompt === null ? null : (
        <PromptDialog act={act} onClose={() => setPrompt(null)} prompt={prompt} />
      )}
      {asking === null ? null : (
        <AskDialog
          act={act}
          ask={asking}
          more={waiting.length}
          task={task ?? null}
          onClose={() => setAsking((current) => (current?.id === asking.id ? null : current))}
          onDone={() => {
            const [next] = waiting;
            setReplied((was) => [...was, asking.id]);
            setAsking(next ?? null);
            if (next === undefined) {
              setTimeout(() => document.querySelector<HTMLElement>("#page h1")?.focus());
            }
          }}
          onNext={() => setAsking(waiting[0] ?? null)}
          settled={!(asks ?? NO_ASKS).some((a) => a.id === asking.id)}
        />
      )}
    </Ctx>
  );
}
