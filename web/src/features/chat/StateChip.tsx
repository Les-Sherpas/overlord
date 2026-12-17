import type { SessionNode } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { type SessionState, statusWord, whyLines } from "@overlord/core/sessions/status";
import { word } from "@overlord/core/vocab";
import { MessageCircleQuestionIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import {
  Popover,
  PopoverContent,
  type PopoverHandle,
  PopoverTrigger,
} from "@/components/ui/popover";
import { NodeLine } from "@/features/sessions/NodeBadge";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { notLiveWhy } from "./NotLive";
import { TaskLink } from "./TaskLink";
import { transcriptText } from "./transcript.i18n";

/** What each state means for the owner, in a sentence. */
function meaning(status: SessionState["status"], vocab: Vocab): string {
  const task = word(vocab, "ticket");
  switch (status) {
    case "working":
      return transcriptText("meaningWorking");
    case "between":
      return transcriptText("meaningBetween", { ticket: task });
    case "idle":
      return transcriptText("meaningIdle", { ticket: task });
    case "stalled":
      return transcriptText("meaningStalled", { ticket: task });
    case "stopped":
      return transcriptText("meaningStopped");
    default:
      return status satisfies never;
  }
}

/**
 * The chat header's state of the session: the status badge (the word under 375px only for a screen reader), or "Waits on
 * you" while a question of its own waits for the owner's answer, and a dot while the stream is down. A tap opens why, where a
 * hover would say nothing on a phone: the state in words and its role, what the snapshot holds of the reason (a
 * wait's cause, a stop, a stall), that the owner's answer is awaited, that the chat is not live, the node it runs on
 * (the header's node badge has no room on a phone), and its task as a link.
 */
export function StateChip({
  handle,
  state,
  vocab,
  roleTitle,
  waitsOnYou,
  notLive,
  project,
  node,
}: {
  /** Opens this chip's popover from a trigger elsewhere too: the header's title block on a phone. */
  readonly handle: PopoverHandle;
  readonly state: SessionState;
  readonly vocab: Vocab;
  /** The session's role, its title in the workspace's words; null when it has none. */
  readonly roleTitle: string | null;
  /** A question of the session waits for the owner on this page. */
  readonly waitsOnYou: boolean;
  /** The chat's event stream is down. */
  readonly notLive: boolean;
  readonly project: string;
  /** The node the session runs on; null for a session this machine runs. */
  readonly node: SessionNode | null;
}) {
  const asking = waitsOnYou && state.status !== "stopped";
  const now = useNowEvery(AGE_STEP_MS);
  const why = whyLines(state);
  return (
    <Popover handle={handle}>
      <PopoverTrigger
        className="relative -my-2 inline-flex shrink-0 items-center rounded-md px-0.5 py-2 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:min-h-11 pointer-coarse:min-w-11 pointer-coarse:justify-center"
        type="button"
      >
        {asking ? (
          <Badge className="h-6 gap-1.5 px-2.5 text-xs max-[374px]:px-2" variant="info">
            <MessageCircleQuestionIcon aria-hidden="true" />
            <span className="max-[374px]:sr-only">{transcriptText("waitsOnYou")}</span>
          </Badge>
        ) : (
          <StatusBadge explained narrow status={state.status} vocab={vocab} />
        )}
        {notLive ? (
          <>
            <span
              aria-hidden="true"
              className="absolute top-1.5 right-0.5 size-2 rounded-full bg-warn-core ring-2 ring-card md:hidden"
            />
            <span className="sr-only md:hidden">{transcriptText("notLiveSr")}</span>
          </>
        ) : null}
      </PopoverTrigger>
      <PopoverContent align="start" className="w-72 gap-2 text-xs text-pretty">
        <p className="font-medium text-foreground">
          {statusWord(state.status, vocab)}
          {roleTitle === null ? null : (
            <span className="font-normal text-muted-foreground"> · {roleTitle}</span>
          )}
        </p>
        <p>{meaning(state.status, vocab)}</p>
        {asking ? <p>{transcriptText("askedYou")}</p> : null}
        {why.map((line) => (
          <p key={line}>{line}</p>
        ))}
        {notLive ? <p>{notLiveWhy()}</p> : null}
        {node === null ? null : <NodeLine node={node} now={now} />}
        {state.task === null ? null : (
          <TaskLink
            className="-mx-1 -mb-1 min-h-9 px-1 text-sm text-primary pointer-coarse:min-h-11"
            project={project}
            task={state.task}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
