import type { AskJson } from "@overlord/api/client/types.gen";
import { askSummary } from "@overlord/core/asks/parseForm";
import { type Needs, needsCount, needsLine } from "@overlord/core/home/needs";
import { useNeeds } from "@overlord/core/home/useNeeds";
import { useQuickAnswer } from "@overlord/core/home/useQuickAnswer";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { usePanel } from "@overlord/core/panel/context";
import { type SessionState, stopReason } from "@overlord/core/sessions/status";
import { capitalise } from "@overlord/core/text";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { stoppedRemedy } from "@overlord/core/workspace/alerts";
import { useRouter } from "@tanstack/react-router";
import { MessageCircleQuestionIcon } from "lucide-react";
import { SessionLink } from "@/components/panel/SessionLink";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { AskMain, sessionNames } from "@/features/workspace/Alerts";
import { WorkspacePage } from "@/features/workspace/Page";
import { NeedsBand } from "./NeedsBand";

/** One row of the strip: 32px at the desk, wrapping under a finger so its buttons keep their 44px. */
const ROW = "flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1 py-1";

/** An ask's row: who asks, its first question, how long it waits, and its answers when one tap can send them. */
export function AskRow({ ask, first }: { readonly ask: AskJson; readonly first: boolean }) {
  const { answer, vocab } = usePanel();
  const now = useNowEvery(AGE_STEP_MS);
  const { choices, failure, send } = useQuickAnswer(ask);
  return (
    <li className={ROW}>
      <Badge variant="accent">
        <MessageCircleQuestionIcon aria-hidden="true" />
        {word(vocab, "ask", { sentence: true })}
      </Badge>
      <SessionLink
        session={ask.session}
        className="font-medium hover:underline pointer-coarse:inline-flex pointer-coarse:min-h-11 pointer-coarse:min-w-11 pointer-coarse:items-center pointer-coarse:justify-center"
      >
        {ask.session}
      </SessionLink>
      <span className="min-w-0 flex-1 basis-48 truncate">
        {/* Who asks, then what: the name and the question otherwise run together as one phrase. */}
        <span aria-hidden="true" className="text-muted-foreground">
          ·{" "}
        </span>
        {askSummary(ask.html)}
      </span>
      <span className="text-2xs tabular-nums">{agoPast(ask.created, now)}</span>
      <span className="flex flex-wrap items-center gap-1">
        {choices?.map((choice) => (
          <Button
            aria-label={`Answer ${ask.session}: ${choice.label}`}
            key={choice.label}
            className="pointer-coarse:min-w-11"
            onClick={() => send(choice)}
            size="sm"
            variant="outline"
          >
            {choice.label}
          </Button>
        ))}
        <Button
          aria-label={choices === null ? `Answer ${ask.session}` : `Open ${ask.session}'s ask`}
          onClick={() => answer(ask)}
          size="sm"
          variant={choices === null && first ? "default" : "ghost"}
        >
          {choices === null ? "Answer" : "Open"}
        </Button>
      </span>
      {failure === null ? null : (
        // Under the buttons the thumb just pressed, in the band's own tone: a toast at the top centre is out of sight.
        <p className="basis-full text-xs font-medium text-pretty" role="alert">
          {failure}
        </p>
      )}
    </li>
  );
}

/**
 * The sessions stopped, in one row as the Sessions panel's banner draws them: the state, each name a link to its chat, why, and the
 * banner's remedy, asking the main session to restart them all: their sessions ended, so their chats answer nothing.
 */
function StoppedRow({
  sessions,
  main,
}: {
  readonly sessions: readonly SessionState[];
  readonly main: string | null;
}) {
  const { vocab } = usePanel();
  const names = sessions.map((a) => a.name);
  return (
    <li className={ROW}>
      <StatusBadge status="stopped" vocab={vocab} />
      <span>{sessionNames(names)}</span>
      {/* From the snapshot alone, a session other than the main session stops only when its session ends. */}
      <span className="min-w-0 flex-1 basis-48">
        {capitalise(stopReason("ended", names.length))}
      </span>
      {main === null ? null : <AskMain main={main} remedy={stoppedRemedy(names)} />}
    </li>
  );
}

/** A stalled session's row: its state, its name (the one link to its chat), and why. */
function SessionRow({ session }: { readonly session: SessionState }) {
  const { vocab } = usePanel();
  return (
    <li className={ROW}>
      <StatusBadge status={session.status} vocab={vocab} />
      <SessionLink
        session={session.name}
        className="font-medium hover:underline pointer-coarse:inline-flex pointer-coarse:min-h-11 pointer-coarse:min-w-11 pointer-coarse:items-center pointer-coarse:justify-center"
      >
        {session.name}
      </SessionLink>
      <span className="min-w-0 flex-1 basis-48 truncate">
        {session.reason ?? session.task?.title ?? ""}
      </span>
    </li>
  );
}

/**
 * The strip's rows in the warn band the Sessions panel's alerts share (`NeedsBand`), the first blocking one first: the stopped
 * sessions, the asks, the stalled sessions. Everything it lists blocks, so it is drawn only while something does.
 */
function Strip({
  folded,
  needs,
  main,
}: {
  readonly folded: boolean;
  readonly needs: Needs;
  readonly main: string | null;
}) {
  const { vocab } = usePanel();
  const stopped = needs.sessions.filter((a) => a.status === "stopped");
  const rows = [
    stopped.length === 0 ? null : <StoppedRow sessions={stopped} key="stopped" main={main} />,
    ...needs.asks.map((ask, i) => <AskRow ask={ask} first={i === 0} key={ask.id} />),
    ...needs.sessions
      .filter((a) => a.status !== "stopped")
      .map((session) => <SessionRow session={session} key={session.name} />),
  ].filter((row) => row !== null);
  return (
    <NeedsBand
      className="sm:px-4 lg:px-10 2xl:px-24"
      folded={folded}
      label="Needs you"
      line={needsLine(needs, vocab)}
      noun="what needs you"
      rows={rows}
    />
  );
}

/**
 * The "Needs you" strip: the sessions stopped (with the restart the Sessions panel's banner offers), every open ask (a
 * plain choice answered in one tap, any other in the ask dialog) and the sessions stalled, read from the snapshot the
 * shell polls. With nothing waiting it draws nothing; new todos are left to the rail's Inbox count. A home no session
 * leads yet heads with it. At the desk the home with a main session has none, the main session's asks waiting in the
 * Brief beside the chat; a phone, whose Brief is a sheet out of sight, draws it over the chat's composer, `folded` to
 * its first row.
 */
export function NeedsYou({
  project,
  folded = false,
}: {
  readonly project: string;
  readonly folded?: boolean;
}) {
  const router = useRouter();
  const read = useNeeds(project);
  if (read === null) {
    return null;
  }
  const { needs, panel } = read;
  // The panel context stays while the strip is empty, so an ask dialog open on the last ask outlives its row.
  return (
    <WorkspacePage
      asks={panel.asks}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      queue={needs.asks}
      vocab={panel.vocab}
    >
      {needsCount(needs) === 0 ? null : (
        <Strip folded={folded} main={panel.table?.workspace.main ?? null} needs={needs} />
      )}
    </WorkspacePage>
  );
}
