import { type Needs, needsCount, needsLine } from "@overlord/core/home/needs";
import { useNeeds } from "@overlord/core/home/useNeeds";
import type { PanelLink } from "@overlord/core/panel/context";
import { usePanel } from "@overlord/core/panel/context";
import { type SessionState, stopReason } from "@overlord/core/sessions/status";
import { capitalise } from "@overlord/core/text";
import { stoppedRemedy } from "@overlord/core/workspace/alerts";
import { useRouter } from "@tanstack/react-router";
import { SessionLink } from "@/components/atoms/SessionLink";
import { BAND_ROW, NeedsBand } from "@/components/molecules/NeedsBand";
import { StatusBadge } from "@/components/molecules/StatusBadge";
import { AskPointerRow } from "@/features/asks/AskPointerRow";
import { AskMain, sessionNames } from "@/features/workspace/Alerts";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";

/** One row of the strip: 32px at the desk, wrapping under a finger so its buttons keep their 44px. */

/** Moves the focus to the page's heading, where an answered ask's row, which held it, has left. */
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
    <li className={BAND_ROW}>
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
    <li className={BAND_ROW}>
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
  className,
  needs,
  main,
}: {
  readonly className: string;
  readonly needs: Needs;
  readonly main: string | null;
}) {
  const { vocab } = usePanel();
  const stopped = needs.sessions.filter((a) => a.status === "stopped");
  const rows = [
    stopped.length === 0 ? null : <StoppedRow sessions={stopped} key="stopped" main={main} />,
    ...needs.asks.map((ask, i) => <AskPointerRow ask={ask} first={i === 0} key={ask.id} />),
    ...needs.sessions
      .filter((a) => a.status !== "stopped")
      .map((session) => <SessionRow session={session} key={session.name} />),
  ].filter((row) => row !== null);
  return (
    <NeedsBand
      className={className}
      label="Needs you"
      line={needsLine(needs, vocab)}
      noun="what needs you"
      rows={rows}
    />
  );
}

/**
 * The "Needs you" strip: the sessions stopped (with the restart the Sessions panel's banner offers), every open ask (Open
 * points at its row in the Questions list, where it is answered) and the sessions stalled, read from the snapshot the
 * shell polls. With nothing waiting it draws nothing; new todos are left to the rail's Messages count. A home no session
 * leads yet heads with it; with a main session it is in the Brief, never over the chat's composer (DESIGN.md rule one).
 */
export function NeedsYou({
  project,
  className = "sm:px-4 lg:px-10 2xl:px-24",
  withoutAsksOf = null,
}: {
  readonly project: string;
  /** The page's margins around the strip; none in the Brief, whose column already has them. */
  readonly className?: string;
  /** A session whose asks another list on the page already holds (the Brief's band, the main session's). */
  readonly withoutAsksOf?: string | null;
}) {
  const router = useRouter();
  const read = useNeeds(project);
  if (read === null) {
    return null;
  }
  const { panel } = read;
  const needs =
    withoutAsksOf === null
      ? read.needs
      : { ...read.needs, asks: read.needs.asks.filter((a) => a.session !== withoutAsksOf) };
  return (
    <WorkspacePage
      asks={panel.asks}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={panel.vocab}
    >
      {needsCount(needs) === 0 ? null : (
        <Strip className={className} main={panel.table?.workspace.main ?? null} needs={needs} />
      )}
    </WorkspacePage>
  );
}
