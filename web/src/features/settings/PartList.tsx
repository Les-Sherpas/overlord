import type { Shown } from "@overlord/core/settings/rows";
import { isScheduleRow, isScheduleSwitch, scheduleIdOf } from "@overlord/core/settings/schedules";
import { ROW_LIST, Row } from "./Row";
import { ScheduleRow } from "./ScheduleRow";

/**
 * Rows in one list: a bordered card unless `nested`, inside a row that already draws one. A schedule is one line with
 * its switch folded in, so its switch row is drawn on its own only when its schedule is not in the list.
 */
export function PartList({
  shown,
  project,
  quietAsk,
  nested = false,
}: {
  readonly shown: readonly Shown[];
  readonly project: string;
  readonly quietAsk: boolean;
  readonly nested?: boolean;
}) {
  const ids = new Set(shown.map(({ row }) => row.id));
  return (
    <ul className={nested ? "flex flex-col divide-y" : ROW_LIST}>
      {shown.map(({ row, label }) => {
        if (isScheduleRow(row)) {
          return <ScheduleRow key={row.id} project={project} row={row} />;
        }
        if (isScheduleSwitch(row) && ids.has(scheduleIdOf(row))) {
          return null;
        }
        return (
          <Row
            key={row.id}
            project={project}
            quietAsk={quietAsk}
            row={row}
            {...(label === undefined ? {} : { label })}
          />
        );
      })}
    </ul>
  );
}
