/**
 * One schedule's panel, the body of its tab in the right dock (the Schedules page portals it there, `ItemSlot`): a
 * user schedule's When, Does and History with its actions in the second row, a system row's When, Does and last run with
 * the way to Settings → Schedules where it is switched and edited, or the Add / Edit form. Escape closes it.
 */

import type { ScheduleRole, ScheduleRun, UserSchedule } from "@overlord/api/client/types.gen";
import { type PanelLink, usePanel } from "@overlord/core/panel/context";
import { checkSchedule, formatRun, nextRuns, SCHEDULE_ZONE } from "@overlord/core/schedules/cron";
import type { ScheduleTableRow } from "@overlord/core/schedules/rows";
import { PREVIEW_RUNS } from "@overlord/core/schedules/useCronEditor";
import { capitalise } from "@overlord/core/text";
import { ago, instant } from "@overlord/core/time";
import { CalendarClockIcon, PencilIcon, PlayIcon, Trash2Icon } from "lucide-react";
import { type ReactNode, type Ref, useId, useState } from "react";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { Button, buttonVariants } from "@/components/ui/button";
import { DockRow } from "@/features/dock/DockRow";
import { useFocusedRef } from "@/lib/focusedRef";
import { followInApp, type InAppLink } from "@/lib/links";
import { useScheduleActions } from "./actions";
import { Runs, StateTag } from "./columns";
import { ScheduleForm } from "./ScheduleForm";
import { schedulePanelText } from "./SchedulePanel.i18n";

/** Lines of a prompt shown before "Show all". */
const PROMPT_LINES = 8;

function Section({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  const id = useId();
  return (
    <section aria-labelledby={id} className="flex flex-col gap-2">
      <h3
        className="border-b border-border-faint pb-1 font-semibold text-muted-foreground text-xs uppercase tracking-wider"
        id={id}
      >
        {title}
      </h3>
      {children}
    </section>
  );
}

/** The sentence, the expression, the clock it runs on and the next five runs. */
function When({ expression, now }: { readonly expression: string; readonly now: number }) {
  const runs = checkSchedule(expression) === null ? nextRuns(expression, now, PREVIEW_RUNS) : [];
  return (
    <Section title={schedulePanelText("when")}>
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
        <Button onClick={() => setAll(!all)} size="xs" variant="ghost">
          {all ? schedulePanelText("showLess") : schedulePanelText("showAll")}
        </Button>
      ) : null}
    </div>
  );
}

function runVariant(run: ScheduleRun) {
  return run.status === "failed" ? "destructive" : "ok";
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
    return <p className="text-muted-foreground">{schedulePanelText("noRun")}</p>;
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
            <Badge className={BRACKET_TAG} variant={runVariant(run)}>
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

function stateOf(schedule: UserSchedule) {
  if (schedule.proposed_by !== null) {
    return "to-enable";
  }
  return schedule.enabled ? "on" : "paused";
}

/** A user schedule's second row and body. */
function UserView({
  schedule,
  roles,
  now,
  onEdit,
  ticketLink,
}: {
  readonly schedule: UserSchedule;
  readonly roles: readonly ScheduleRole[];
  readonly now: number;
  readonly onEdit: () => void;
  readonly ticketLink: (slug: string) => InAppLink;
}) {
  const { project, hrefOf, open } = usePanel();
  const actions = useScheduleActions(schedule);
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
              <Button onClick={actions.toggle.run} size="xs">
                {schedulePanelText("enable")}
              </Button>
            ) : null}
            <Button
              disabled={actions.runNow === null}
              onClick={() => actions.runNow?.()}
              size="xs"
              variant="outline"
            >
              <PlayIcon aria-hidden="true" /> {schedulePanelText("runNow")}
            </Button>
            {proposal ? null : (
              <Button onClick={actions.toggle.run} size="xs" variant="outline">
                {actions.toggle.word}
              </Button>
            )}
            <Button onClick={onEdit} size="xs" variant="outline">
              <PencilIcon aria-hidden="true" /> {schedulePanelText("edit")}
            </Button>
            <Button
              aria-label={schedulePanelText("delete")}
              onClick={actions.remove}
              size="icon-xs"
              title={schedulePanelText("delete")}
              variant="destructive"
            >
              <Trash2Icon aria-hidden="true" />
            </Button>
          </>
        }
        facts={
          <>
            <StateTag state={stateOf(schedule)} />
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
            {schedulePanelText("proposedBy", { who: schedule.proposed_by ?? "" })}
          </p>
        ) : null}
        <When expression={schedule.schedule} now={now} />
        <Section title={schedulePanelText("does")}>
          <p>
            <span className="font-mono">{schedule.profile}</span>
            {role === undefined ? null : (
              <span className="text-muted-foreground"> — {role.about}</span>
            )}
          </p>
          <p className="font-mono text-xs">
            {schedule.model ?? (
              <span className="text-muted-foreground">
                {role === undefined
                  ? schedulePanelText("defaultModel")
                  : schedulePanelText("defaultModelOf", { model: role.default_model })}
              </span>
            )}
          </p>
          <Prompt text={schedule.prompt} />
        </Section>
        <Section title={schedulePanelText("history")}>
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
            <StateTag state={row.state} />
            <span className="min-w-0 truncate">{schedulePanelText("system")}</span>
          </>
        }
      />
      <div className="flex flex-col gap-5 overflow-y-auto p-4 text-sm">
        <h2 className="font-mono font-semibold text-base [overflow-wrap:anywhere]">{cron.name}</h2>
        <When expression={cron.schedule} now={now} />
        <Section title={schedulePanelText("does")}>
          <p className="font-mono text-xs">
            {schedulePanelText("queues", { action: cron.action })}
          </p>
          {args === "{}" ? null : (
            <pre className="whitespace-pre-wrap rounded-md bg-muted px-3 py-2 font-mono text-xs [overflow-wrap:anywhere]">
              {args}
            </pre>
          )}
        </Section>
        <Section title={schedulePanelText("lastRun")}>
          {row.last === null ? (
            <p className="text-muted-foreground">{schedulePanelText("neverRun")}</p>
          ) : (
            <p className={row.last.failed ? "text-destructive" : undefined}>
              {row.last.status} {ago(row.last.at, now)}
            </p>
          )}
        </Section>
        <a
          className={buttonVariants({ className: "w-fit", size: "sm", variant: "outline" })}
          href={hrefOf(settings)}
          onClick={(event) => followInApp(event, () => open(settings))}
        >
          <CalendarClockIcon aria-hidden="true" /> {schedulePanelText("changeInSettings")}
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
  onEdit,
  onLeaveEdit,
  onSaved,
}: {
  readonly row: ScheduleTableRow | null;
  readonly editing: boolean;
  readonly roles: readonly ScheduleRole[];
  readonly now: number;
  readonly ref: Ref<HTMLElement>;
  readonly settings: PanelLink;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly onClose: () => void;
  readonly onEdit: () => void;
  readonly onLeaveEdit: () => void;
  readonly onSaved: (saved: UserSchedule) => void;
}) {
  const { project } = usePanel();
  const focused = useFocusedRef(ref);
  const schedule = row?.kind === "user" ? row.schedule : null;
  return (
    <section
      aria-label={row === null ? schedulePanelText("newSchedule") : row.label}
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
            facts={
              <span>
                {schedule === null
                  ? schedulePanelText("newSchedule")
                  : schedulePanelText("editName", { name: schedule.name })}
              </span>
            }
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
          onEdit={onEdit}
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
