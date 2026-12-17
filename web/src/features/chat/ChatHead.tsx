import type { TableTicket } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";
import { SquareTerminalIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { type PopoverHandle, PopoverTrigger } from "@/components/ui/popover";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useOpenTerminal } from "@/features/terminal/useOpenTerminal";
import { NotLive } from "./NotLive";
import { TaskLabel } from "./TaskLink";
import { transcriptText } from "./transcript.i18n";

/**
 * The chat head's title: the session's name. On a phone the home's head names the main session as its tab does, by the
 * vocabulary's word: a generated name cut to a few letters would leave the owner unsure whom they write to (the box's
 * placeholder still names it). Another session's name takes up to two lines there, broken at its hyphens, and a session
 * on a task names it under them: three lines of 47px fit the 56px bar, and the whole block is one 44px-plus tap that
 * explains the state through `whyHandle`, as the chip does (the task is a link there, a 44px row, and the chevron
 * before the block goes back to it).
 */
export function ChatTitle({
  main,
  phone,
  session,
  task,
  whyHandle,
  words,
}: {
  /** The session is the workspace's main session. */
  readonly main: boolean;
  readonly phone: boolean;
  readonly session: string;
  /** The task the session is on; null when it is on none, or is the main session. */
  readonly task: Pick<TableTicket, "id" | "title"> | null;
  readonly whyHandle: PopoverHandle;
  readonly words: Vocab;
}) {
  const name = phone ? (
    <span className="line-clamp-2 break-words whitespace-normal">{session}</span>
  ) : (
    session
  );
  if (phone && main) {
    return word(words, "main-session", { sentence: true });
  }
  if (phone && task !== null) {
    return (
      <PopoverTrigger
        className="flex min-h-11 w-full min-w-0 flex-col items-start justify-center rounded-md text-left leading-tight outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
        handle={whyHandle}
      >
        {name}
        <span className="flex w-full min-w-0 gap-1 text-xs font-normal text-muted-foreground">
          <TaskLabel task={task} />
        </span>
      </PopoverTrigger>
    );
  }
  return name;
}

/**
 * The right of the chat head's toolbar, off a phone: the queue's count and a lost stream.
 */
export function ChatNotices({
  notLive,
  queued,
}: {
  /** The stream is lost while the session runs. */
  readonly notLive: boolean;
  /** How many messages the agent holds in its queue. */
  readonly queued: number;
}) {
  return (
    <span className="ml-auto flex shrink-0 items-center gap-x-3">
      {queued > 0 ? (
        <span className="tabular-nums">{transcriptText("queuedCount", { n: queued })}</span>
      ) : null}
      {notLive ? <NotLive /> : null}
    </span>
  );
}

/**
 * The chat head's Terminal, an icon alone, off a phone. The page header draws it in its edge group, one family with the
 * Questions and dock buttons. The navigator, the system prompt and Details are rows of the composer's "…" door.
 */
export function TerminalButton({
  project,
  session,
}: {
  readonly project: string;
  readonly session: string;
}) {
  const dock = useDockOrNull();
  const openTerminal = useOpenTerminal(project);
  return (
    <Button
      aria-label={transcriptText("openTerminal")}
      className="text-muted-foreground"
      onClick={() => void openTerminal(session === dock?.main ? {} : { session })}
      size="icon-header"
      title={transcriptText("terminal")}
      variant="outline"
    >
      <SquareTerminalIcon aria-hidden="true" />
    </Button>
  );
}
