/**
 * One schedule on one line of the Schedules section: its name and what it queues, its schedule in words with the
 * expression beside it in mono, when it fires next (on the daemon's clock), its switch and Edit. The switch writes at
 * once through the schedule's switch row; Edit opens the editor.
 */

import type { SettingRow } from "@overlord/api/client/types.gen";
import { useSettingsRow } from "@overlord/api/settings/query";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import {
  checkSchedule,
  describeSchedule,
  formatRun,
  nextRuns,
} from "@overlord/core/schedules/cron";
import { useSettingWrite } from "@overlord/core/settings/row";
import { description, switchOn } from "@overlord/core/settings/rows";
import { switchIdOf } from "@overlord/core/settings/schedules";
import { PencilIcon } from "lucide-react";
import { memo, useState } from "react";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { ScheduleEditor } from "./ScheduleEditor";
import { scheduleRowText } from "./ScheduleRow.i18n";

/** How many fire times the line names. */
const LINE_RUNS = 2;

type Toggle = {
  readonly on: boolean;
  readonly disabled: boolean;
  readonly change: (on: boolean) => void;
  readonly error: string | undefined;
};

/** When the schedule fires next, as the line says it. */
function nextText(schedule: string, now: number): string {
  if (checkSchedule(schedule) !== null) {
    return "";
  }
  const runs = nextRuns(schedule, now, LINE_RUNS);
  return runs.length === 0
    ? scheduleRowText("never")
    : scheduleRowText("next", {
        runs: runs.map((run) => formatRun(run, now)).join(scheduleRowText("runSeparator")),
      });
}

function ScheduleLine({
  row,
  project,
  toggle,
}: {
  readonly row: SettingRow;
  readonly project: string;
  readonly toggle: Toggle | null;
}) {
  const now = useNowEvery(AGE_STEP_MS);
  const [editing, setEditing] = useState(false);
  const schedule = row.value ?? "";
  const words = describeSchedule(schedule);
  const next = toggle?.on === false ? "" : nextText(schedule, now);
  const queues = description(row);
  return (
    <li className="flex flex-col gap-2 px-4 py-3.5" data-setting={row.id}>
      <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
        <div className="flex min-w-[min(100%,14rem)] flex-1 flex-col gap-0.5">
          <div className="flex flex-wrap items-baseline gap-x-2">
            <span className="font-medium [overflow-wrap:break-word]">{row.label}</span>
            {queues === "" ? null : (
              <span className="text-(length:--text-sm) text-muted-foreground">{queues}</span>
            )}
          </div>
          <p className="flex flex-wrap items-baseline gap-x-2 text-sm">
            {words === null ? null : <span>{words}</span>}
            <code className="break-all text-muted-foreground text-xs">{schedule}</code>
          </p>
          {next === "" ? null : (
            <p className="text-muted-foreground text-xs tabular-nums">{next}</p>
          )}
        </div>
        <div className="flex shrink-0 items-center gap-3" data-control={true}>
          {toggle === null ? null : (
            <span className="flex items-center gap-2">
              <Switch
                aria-label={scheduleRowText("switch", { name: row.label })}
                checked={toggle.on}
                disabled={toggle.disabled}
                onCheckedChange={toggle.change}
              />
              <span aria-hidden="true" className="w-6 text-muted-foreground text-xs">
                {scheduleRowText(toggle.on ? "on" : "off")}
              </span>
            </span>
          )}
          <Button
            aria-label={scheduleRowText("editSchedule", { name: row.label })}
            onClick={() => setEditing(true)}
            size="sm"
            variant="outline"
          >
            <PencilIcon aria-hidden="true" />
            {scheduleRowText("edit")}
          </Button>
        </div>
      </div>
      {toggle?.error === undefined ? null : (
        <Callout title={scheduleRowText("notSaved")} tone="fault">
          {toggle.error}
        </Callout>
      )}
      <ScheduleEditor onOpenChange={setEditing} open={editing} project={project} row={row} />
    </li>
  );
}

/** A schedule line whose switch row was read: the switch writes through that row. */
function SwitchedLine({
  row,
  switchRow,
  project,
}: {
  readonly row: SettingRow;
  readonly switchRow: SettingRow;
  readonly project: string;
}) {
  const write = useSettingWrite({
    beforeRequest: () => undefined,
    onRefreshed: () => undefined,
    project,
    row: switchRow,
  });
  const toggle: Toggle = {
    change: (on) => write.request({ unset: false, value: on ? "on" : "off" }),
    disabled: write.writing,
    error: write.error,
    on: switchOn(switchRow),
  };
  return <ScheduleLine project={project} row={row} toggle={toggle} />;
}

/** A schedule row (`cron.<name>`) as one line, with its switch row (`cron.<name>.enabled`) folded in. */
export const ScheduleRow = memo(function ScheduleRow({
  row,
  project,
}: {
  readonly row: SettingRow;
  readonly project: string;
}) {
  const switchRow = useSettingsRow(project, switchIdOf(row));
  return switchRow === undefined ? (
    <ScheduleLine project={project} row={row} toggle={null} />
  ) : (
    <SwitchedLine project={project} row={row} switchRow={switchRow} />
  );
});
