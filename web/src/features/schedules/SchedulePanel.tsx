/**
 * One schedule's panel, the body of its tab in the right dock (the Schedules page portals it there, `ItemSlot`): a
 * user schedule's When, Does and History with its actions in the second row, a system row's When, Does and last run with
 * the way to Settings → Schedules where it is switched and edited, or the Add / Edit form. Escape closes it.
 */

import type { ScheduleRole, ScheduleRun, UserSchedule } from "@overlord/api/client/types.gen";
import type { ScheduleAcknowledgement } from "@overlord/api/schedules";
import { levelWord } from "@overlord/core/chat/thinking";
import { type PanelLink, usePanel } from "@overlord/core/panel/context";
import { checkSchedule, formatRun, nextRuns, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import type { ScheduleTableRow } from "@overlord/core/schedules/rows";
import { PREVIEW_RUNS } from "@overlord/core/schedules/useCronEditor";
import { capitalise } from "@overlord/core/text";
import { ago, instant } from "@overlord/core/time";
import { CalendarClockIcon, PencilIcon, PlayIcon, Trash2Icon } from "lucide-react";
import { type ReactNode, type Ref, useId, useState } from "react";
import { Badge, BRACKET_TAG } from "@/components/atoms/Badge";
import { Button, buttonVariants } from "@/components/atoms/Button";
import { DockRow } from "@/components/atoms/DockRow";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { useFocusedRef } from "@/lib/focusedRef";
import { followInApp, type InAppLink } from "@/lib/links";
import { Runs } from "./Runs";
import { ScheduleForm } from "./ScheduleForm";
import { useScheduleActions } from "./ScheduleMenu";
import { ScheduleStateTag } from "./ScheduleStateTag";

/** Lines of a prompt shown before "Show all". */
const PROMPT_LINES = 8;

function Section({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="flex flex-col gap-2">
      <SectionHeading id={id} rule>
        {title}
      </SectionHeading>
      {children}
    </section>
  );
}

/** The sentence, the expression, the clock it runs on and the next five runs. */
function When({ expression, now }: { readonly expression: string; readonly now: number }) {
  const runs = checkSchedule(expression) === null ? nextRuns(expression, now, PREVIEW_RUNS) : [];
  return (
    <Section title="When">
      <p>
        <Runs expression={expression} />
      </p>
      <p className="font-mono text-muted-foreground text-xs">
        {expression} · {SCHEDULE_ZONE}
      </p>
      {runs.length === 0 ? null : (
        <ol className="text-sm tabular-nums">
          {runs.map((run) => (
            <li key={run}>{capitalise(formatRun(run, now))}</li>
          ))}
        </ol>
      )}
    </Section>
  );
}

/** A prompt, pre-wrapped, cut after eight lines until the reader asks for the rest. */
function Prompt({ text }: { readonly text: string }) {
  const [all, setAll] = useState(false);
  const long = text.split("\n").length > PROMPT_LINES;
  return (
    <div className="flex flex-col items-start gap-1">
      <p
        className="whitespace-pre-wrap rounded-md bg-muted px-3 py-2 font-mono text-xs [overflow-wrap:anywhere]"
        style={
          long && !all
            ? {
                display: "-webkit-box",
                overflow: "hidden",
                WebkitBoxOrient: "vertical",
                WebkitLineClamp: PROMPT_LINES,
              }
            : undefined
        }
      >
        {text}
      </p>
      {long ? (
        <Button onClick={() => setAll(!all)} size="inline" variant="ghost">
          {all ? "Show less" : "Show all"}
        </Button>
      ) : null}
    </div>
  );
}

function History({
  runs,
  now,
  ticketLink,
  sessionLink,
}: {
  readonly runs: readonly ScheduleRun[];
  readonly now: number;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly sessionLink: (name: string) => InAppLink;
}) {
  if (runs.length === 0) {
    return <p className="text-muted-foreground">No run yet. Run now to try it.</p>;
  }
  const link = (to: InAppLink, text: string) => (
    <a
      className="font-mono text-primary text-xs underline-offset-2 hover:underline"
      href={to.href}
      onClick={(event) => followInApp(event, to.follow)}
    >
      {text}
    </a>
  );
  return (
    <ol className="flex flex-col gap-2">
      {runs.map((run) => (
        <li className="flex flex-col gap-0.5" key={run.id}>
          <span className="flex flex-wrap items-center gap-x-2">
            <time className="text-muted-foreground text-xs tabular-nums" dateTime={run.at}>
              {formatRun(Date.parse(run.at), now)} · {ago(instant(run.at), now)}
            </time>
            <Badge className={BRACKET_TAG} variant={run.status === "failed" ? "destructive" : "ok"}>
              {run.status}
            </Badge>
            {run.ticket === null ? null : link(ticketLink(run.ticket), run.ticket)}
            {run.session === null ? null : link(sessionLink(run.session), run.session)}
          </span>
          {run.error === null ? null : (
            <span className="text-destructive text-xs [overflow-wrap:anywhere]">{run.error}</span>
          )}
        </li>
      ))}
    </ol>
  );
}

/** A user schedule's second row and body. */
function UserView({
  schedule,
  roles,
  now,
  onDeleted,
  onEdit,
  onToggled,
  ticketLink,
}: {
  readonly schedule: UserSchedule;
  readonly roles: readonly ScheduleRole[];
  readonly now: number;
  readonly onDeleted: () => void;
  readonly onEdit: () => void;
  readonly onToggled: ScheduleAcknowledgement | undefined;
  readonly ticketLink: (slug: string) => InAppLink;
}) {
  const { project, hrefOf, open } = usePanel();
  const actions = useScheduleActions(schedule, onDeleted, onToggled);
  const proposal = schedule.proposed_by !== null;
  const role = roles.find((r) => r.id === schedule.profile);
  const sessionLink = (name: string): InAppLink => {
    const to: PanelLink = { params: { name }, search: { project }, to: "/sessions/$name" };
    return { follow: () => open(to), href: hrefOf(to) };
  };
  return (
    <>
      <DockRow
        actions={
          <>
            {proposal ? (
              <Button onClick={actions.toggle.run} size="inline">
                Enable
              </Button>
            ) : null}
            <Button
              disabled={actions.runNow === null}
              onClick={() => actions.runNow?.()}
              size="inline"
              variant="outline"
            >
              <PlayIcon aria-hidden="true" /> Run now
            </Button>
            {proposal ? null : (
              <Button onClick={actions.toggle.run} size="inline" variant="outline">
                {actions.toggle.word}
              </Button>
            )}
            <Button onClick={onEdit} size="inline" variant="outline">
              <PencilIcon aria-hidden="true" /> Edit
            </Button>
            <Button
              aria-label="Delete"
              onClick={actions.remove}
              size="inline"
              iconOnly
              title="Delete"
              variant="destructive"
            >
              <Trash2Icon aria-hidden="true" />
            </Button>
          </>
        }
        facts={
          <>
            <ScheduleStateTag state={proposal ? "to-enable" : schedule.enabled ? "on" : "paused"} />
          </>
        }
      />
      <div className="flex flex-col gap-5 overflow-y-auto p-4 text-sm">
        <h2 className="font-semibold text-base text-pretty [overflow-wrap:anywhere]">
          {schedule.title}
        </h2>
        <p className="-mt-4 font-mono text-muted-foreground text-xs [overflow-wrap:anywhere]">
          {schedule.name}
        </p>
        {proposal ? (
          <p className="text-info text-xs">
            Proposed by {schedule.proposed_by} — paused until you enable it.
          </p>
        ) : null}
        <When expression={schedule.schedule} now={now} />
        <Section title="Does">
          <p>
            <span className="font-mono">{schedule.profile}</span>
            {role === undefined ? null : (
              <span className="text-muted-foreground"> — {role.about}</span>
            )}
          </p>
          <p className="font-mono text-xs [overflow-wrap:anywhere]">
            {schedule.repo ?? <span className="text-muted-foreground">default repository</span>}
          </p>
          <p className="font-mono text-xs [overflow-wrap:anywhere]">
            {schedule.modelChoice === undefined ? (
              (schedule.model ?? (
                <span className="text-muted-foreground">
                  default model{role === undefined ? "" : ` (${role.default_model})`}
                </span>
              ))
            ) : (
              <>
                {schedule.modelChoice.model}
                {schedule.modelChoice.thinking === null
                  ? ""
                  : ` · ${levelWord(schedule.modelChoice.thinking)} effort`}
              </>
            )}
          </p>
          <Prompt text={schedule.prompt} />
        </Section>
        <Section title="History">
          <History
            now={now}
            runs={schedule.runs}
            sessionLink={sessionLink}
            ticketLink={ticketLink}
          />
        </Section>
      </div>
    </>
  );
}

/** A system row's second row and body: read-only, its switch and editor are Settings → Schedules'. */
function SystemView({
  row,
  now,
  settings,
}: {
  readonly row: Extract<ScheduleTableRow, { readonly kind: "system" }>;
  readonly now: number;
  readonly settings: PanelLink;
}) {
  const { hrefOf, open } = usePanel();
  const { cron } = row;
  const args = JSON.stringify(cron.args);
  return (
    <>
      <DockRow
        facts={
          <>
            <ScheduleStateTag state={row.state} />
            <span className="min-w-0 truncate">System schedule</span>
          </>
        }
      />
      <div className="flex flex-col gap-5 overflow-y-auto p-4 text-sm">
        <h2 className="font-mono font-semibold text-base [overflow-wrap:anywhere]">{cron.name}</h2>
        <When expression={cron.schedule} now={now} />
        <Section title="Does">
          <p className="font-mono text-xs">queues {cron.action}</p>
          {args === "{}" ? null : (
            <pre className="whitespace-pre-wrap rounded-md bg-muted px-3 py-2 font-mono text-xs [overflow-wrap:anywhere]">
              {args}
            </pre>
          )}
        </Section>
        <Section title="Last run">
          {row.last === null ? (
            <p className="text-muted-foreground">Never run.</p>
          ) : (
            <p className={row.last.failed ? "text-destructive" : undefined}>
              {row.last.status} {ago(row.last.at, now)}
            </p>
          )}
        </Section>
        <a
          className={buttonVariants({ className: "w-fit", size: "dense", variant: "outline" })}
          href={hrefOf(settings)}
          onClick={(event) => followInApp(event, () => open(settings))}
        >
          <CalendarClockIcon aria-hidden="true" /> Change it in Settings → Schedules
        </a>
      </div>
    </>
  );
}

/**
 * The tab's content for the open row (`row`) or, with none, the new-schedule form. `editing` swaps a user schedule's
 * view for its form; `onSaved` gets the schedule as stored.
 */
export function SchedulePanel({
  row,
  editing,
  roles,
  now,
  ref,
  settings,
  ticketLink,
  onClose,
  onDeleted,
  onEdit,
  onLeaveEdit,
  onSaved,
  onToggled,
}: {
  readonly row: ScheduleTableRow | null;
  readonly editing: boolean;
  readonly roles: readonly ScheduleRole[];
  readonly now: number;
  readonly ref: Ref<HTMLElement>;
  readonly settings: PanelLink;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly onClose: () => void;
  readonly onDeleted: () => void;
  readonly onEdit: () => void;
  readonly onLeaveEdit: () => void;
  readonly onSaved: (saved: UserSchedule) => void;
  readonly onToggled?: ScheduleAcknowledgement;
}) {
  const { project } = usePanel();
  const focused = useFocusedRef(ref);
  const schedule = row?.kind === "user" ? row.schedule : null;
  return (
    <section
      aria-label={row === null ? "New schedule" : row.label}
      className="flex min-h-0 flex-1 flex-col outline-none"
      onKeyDown={(event) => {
        const inside = event.target instanceof Node && event.currentTarget.contains(event.target);
        if (event.key === "Escape" && inside && !event.defaultPrevented) {
          event.preventDefault();
          onClose();
        }
      }}
      ref={focused}
      tabIndex={-1}
    >
      {row === null || (row.kind === "user" && editing) ? (
        <>
          <DockRow
            facts={<span>{schedule === null ? "New schedule" : `Edit ${schedule.name}`}</span>}
          />
          <ScheduleForm
            onCancel={schedule === null ? onClose : onLeaveEdit}
            onSaved={onSaved}
            project={project}
            roles={roles}
            schedule={schedule}
          />
        </>
      ) : row.kind === "user" ? (
        <UserView
          now={now}
          onDeleted={onDeleted}
          onEdit={onEdit}
          onToggled={onToggled}
          roles={roles}
          schedule={row.schedule}
          ticketLink={ticketLink}
        />
      ) : (
        <SystemView now={now} row={row} settings={settings} />
      )}
    </section>
  );
}
