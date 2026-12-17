/**
 * The schedule editor's builder: a preset (every N minutes, hourly, daily, weekly, monthly) with the few controls it
 * needs, or Custom with a picker for each of the five fields. Every control rewrites the editor's text; a text the
 * builder cannot show says so and sends the reader to Advanced.
 */

import { locale } from "@overlord/core/i18n/language";
import {
  FIELD_RANGE,
  type Field,
  type FieldName,
  type Fields,
  PRESETS,
  type PresetId,
  parseTime,
  presetLabel,
  single,
  timeText,
  withValues,
} from "@overlord/core/schedules/cronFields";
import type { ScheduleEditorState } from "@overlord/core/schedules/useCronEditor";
import { useId, useState } from "react";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { isOneOf } from "@/lib/oneOf";
import { scheduleBuilderText } from "./ScheduleBuilder.i18n";

type Chip = readonly [number, string];

/** The weekdays Monday first, each its cron number and its short name in the panel's language. */
function weekdays(): readonly Chip[] {
  const format = new Intl.DateTimeFormat(locale(), { timeZone: "UTC", weekday: "short" });
  // 7 January 2024 is a Sunday: cron's day 0.
  return [1, 2, 3, 4, 5, 6, 0].map((day) => [day, format.format(Date.UTC(2024, 0, 7 + day))]);
}

/** The months, each its cron number and its short name in the panel's language. */
function months(): readonly Chip[] {
  const format = new Intl.DateTimeFormat(locale(), { month: "short", timeZone: "UTC" });
  return Array.from({ length: 12 }, (_, i) => [i + 1, format.format(Date.UTC(2024, i, 1))]);
}

type FieldKeys = Readonly<
  Record<"name" | "every" | "step" | "units", Parameters<typeof scheduleBuilderText>[0]>
>;

const LABELS: Readonly<Record<FieldName, FieldKeys>> = {
  day: { every: "everyDay", name: "fieldDay", step: "stepDays", units: "unitsDays" },
  hour: { every: "everyHour", name: "fieldHour", step: "stepHours", units: "unitsHours" },
  minute: { every: "everyMinute", name: "fieldMinute", step: "stepMinutes", units: "unitsMinutes" },
  month: { every: "everyMonth", name: "fieldMonth", step: "stepMonths", units: "unitsMonths" },
  weekday: { every: "everyDay", name: "fieldWeekday", step: "stepDays", units: "unitsDays" },
};

/** A whole number in `min`..`max`: it keeps what is typed until the field rests, and writes only a valid number. */
function NumberField({
  label,
  value,
  min,
  max,
  onCommit,
}: {
  readonly label: string;
  readonly value: number;
  readonly min: number;
  readonly max: number;
  readonly onCommit: (n: number) => void;
}) {
  const [draft, setDraft] = useState(String(value));
  const [seen, setSeen] = useState(value);
  if (seen !== value) {
    setSeen(value);
    setDraft(String(value));
  }
  const typed = Number(draft);
  return (
    <Input
      aria-invalid={!(draft !== "" && Number.isInteger(typed) && typed >= min && typed <= max)}
      aria-label={label}
      className="w-20 tabular-nums"
      inputMode="numeric"
      max={max}
      min={min}
      onBlur={() => setDraft(String(value))}
      onChange={(e) => {
        setDraft(e.target.value);
        const n = Number(e.target.value);
        if (e.target.value !== "" && Number.isInteger(n) && n >= min && n <= max) {
          onCommit(n);
        }
      }}
      required
      step={1}
      type="number"
      value={draft}
    />
  );
}

/** A time of day in the browser's own time field. */
function TimeField({
  hour,
  minute,
  onCommit,
}: {
  readonly hour: number;
  readonly minute: number;
  readonly onCommit: (time: { readonly hour: number; readonly minute: number }) => void;
}) {
  return (
    <Input
      aria-label={scheduleBuilderText("timeOfDay")}
      className="w-28 tabular-nums"
      onChange={(e) => {
        const time = parseTime(e.target.value);
        if (time !== null) {
          onCommit(time);
        }
      }}
      required
      type="time"
      value={timeText(hour, minute)}
    />
  );
}

/** Values ticked from a list of chips; the last one stays ticked, as a field names at least one value. */
function Chips({
  label,
  options,
  values,
  onChange,
}: {
  readonly label: string;
  readonly options: readonly Chip[];
  readonly values: readonly number[];
  readonly onChange: (values: number[]) => void;
}) {
  return (
    <ToggleGroup
      aria-label={label}
      className="flex w-full flex-wrap gap-1"
      multiple
      onValueChange={(next) => onChange(next.map(Number))}
      value={values.map(String)}
    >
      {options.map(([value, text]) => (
        <ToggleGroupItem
          className="min-w-9 tabular-nums"
          key={value}
          size="row"
          value={String(value)}
          variant="button"
        >
          {text}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}

function range(min: number, max: number): [number, string][] {
  return Array.from({ length: max - min + 1 }, (_, i) => [min + i, String(min + i)]);
}

/** The chips of a field, its names read in the panel's language when it is called. */
function chips(name: FieldName): readonly Chip[] {
  switch (name) {
    case "month":
      return months();
    case "weekday":
      return weekdays();
    default:
      return range(FIELD_RANGE[name].min, FIELD_RANGE[name].max);
  }
}

type Mode = "every" | "step" | "at";

const MODES: readonly Mode[] = ["every", "step", "at"];

/** The field `mode` starts as, from the field it replaces. */
function startOf(name: FieldName, mode: Mode, from: Field): Field {
  if (mode === "every") {
    return { kind: "every" };
  }
  if (mode === "step") {
    return {
      kind: "step",
      step: from.kind === "step" ? from.step : Math.min(2, FIELD_RANGE[name].max),
    };
  }
  return from.kind === "at" ? from : { kind: "at", values: [FIELD_RANGE[name].min] };
}

/** One field of Custom: how it repeats, then the numbers or chips that say it. */
function FieldRow({
  name,
  field,
  onChange,
}: {
  readonly name: FieldName;
  readonly field: Field;
  readonly onChange: (field: Field) => void;
}) {
  const keys = LABELS[name];
  const title = scheduleBuilderText(keys.name);
  const items = MODES.map((mode) => ({
    label: scheduleBuilderText(
      mode === "every" ? keys.every : mode === "step" ? keys.step : "onlyAt",
    ),
    value: mode,
  }));
  return (
    <div className="flex flex-col gap-1.5" data-field={name}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <span className="w-32 shrink-0 text-muted-foreground text-xs">{title}</span>
        <Select
          items={items}
          onValueChange={(mode) => {
            if (isOneOf(MODES, mode) && mode !== field.kind) {
              onChange(startOf(name, mode, field));
            }
          }}
          value={field.kind}
        >
          <SelectTrigger
            aria-label={scheduleBuilderText("howOften", { field: title })}
            className="w-44"
            size="sm"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {items.map((item) => (
              <SelectItem key={item.value} value={item.value}>
                {item.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {field.kind === "step" ? (
          <NumberField
            label={scheduleBuilderText("stepField", {
              field: title,
              units: scheduleBuilderText(keys.units),
            })}
            max={FIELD_RANGE[name].max}
            min={1}
            onCommit={(step) => onChange({ kind: "step", step })}
            value={field.step}
          />
        ) : null}
      </div>
      {field.kind === "at" ? (
        <Chips
          label={scheduleBuilderText("onlyAtField", { field: title })}
          onChange={(values) => onChange(withValues(values, field))}
          options={chips(name)}
          values={field.values}
        />
      ) : null}
    </div>
  );
}

function CustomFields({
  editor,
  fields,
}: {
  readonly editor: ScheduleEditorState;
  readonly fields: Fields;
}) {
  const names: readonly FieldName[] = ["minute", "hour", "day", "month", "weekday"];
  return (
    <div className="flex flex-col gap-3">
      {names.map((name) => (
        <FieldRow
          field={fields[name]}
          key={name}
          name={name}
          onChange={(next) => editor.setField(name, next)}
        />
      ))}
    </div>
  );
}

/** The time of day a daily, weekly or monthly preset runs at. */
function TimeRow({
  editor,
  fields,
}: {
  readonly editor: ScheduleEditorState;
  readonly fields: Fields;
}) {
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
      <span className="w-32 shrink-0 text-muted-foreground text-xs">
        {scheduleBuilderText("at")}
      </span>
      <TimeField
        hour={single(fields.hour) ?? 0}
        minute={single(fields.minute) ?? 0}
        onCommit={({ hour, minute }) =>
          editor.setFields({
            ...fields,
            hour: { kind: "at", values: [hour] },
            minute: { kind: "at", values: [minute] },
          })
        }
      />
    </div>
  );
}

function PresetControls({
  preset,
  editor,
  fields,
}: {
  readonly preset: PresetId;
  readonly editor: ScheduleEditorState;
  readonly fields: Fields;
}) {
  switch (preset) {
    case "minutes":
      return (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          {scheduleBuilderText.rich("everyMinutes", {
            field: (
              <NumberField
                label={scheduleBuilderText("minutesBetween")}
                max={FIELD_RANGE.minute.max}
                min={1}
                onCommit={(step) => editor.setField("minute", { kind: "step", step })}
                value={fields.minute.kind === "step" ? fields.minute.step : 1}
              />
            ),
          })}
        </div>
      );
    case "hourly":
      return (
        <div className="flex flex-wrap items-center gap-2 text-sm">
          {scheduleBuilderText.rich("onMinute", {
            field: (
              <NumberField
                label={scheduleBuilderText("minuteOfHour")}
                max={FIELD_RANGE.minute.max}
                min={FIELD_RANGE.minute.min}
                onCommit={(minute) => editor.setField("minute", { kind: "at", values: [minute] })}
                value={single(fields.minute) ?? 0}
              />
            ),
          })}
        </div>
      );
    case "daily":
      return <TimeRow editor={editor} fields={fields} />;
    case "weekly":
      return (
        <div className="flex flex-col gap-3">
          <Chips
            label={scheduleBuilderText("daysOfWeek")}
            onChange={(values) => editor.setField("weekday", withValues(values, fields.weekday))}
            options={weekdays()}
            values={fields.weekday.kind === "at" ? fields.weekday.values : []}
          />
          <TimeRow editor={editor} fields={fields} />
        </div>
      );
    case "monthly":
      return (
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2 text-sm">
            {scheduleBuilderText.rich("onDay", {
              field: (
                <NumberField
                  label={scheduleBuilderText("dayOfMonth")}
                  max={FIELD_RANGE.day.max}
                  min={FIELD_RANGE.day.min}
                  onCommit={(day) => editor.setField("day", { kind: "at", values: [day] })}
                  value={single(fields.day) ?? 1}
                />
              ),
            })}
          </div>
          <TimeRow editor={editor} fields={fields} />
        </div>
      );
    case "custom":
      return <CustomFields editor={editor} fields={fields} />;
  }
}

export function ScheduleBuilder({ editor }: { readonly editor: ScheduleEditorState }) {
  const { fields, preset } = editor;
  const id = useId();
  if (fields === null || preset === null) {
    return <p className="text-muted-foreground text-sm">{scheduleBuilderText("unsupported")}</p>;
  }
  const items = PRESETS.map((p) => ({ label: presetLabel(p), value: p }));
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <Label className="w-32 shrink-0 text-muted-foreground text-xs" htmlFor={id}>
          {scheduleBuilderText("repeat")}
        </Label>
        <Select
          items={items}
          onValueChange={(next) => {
            if (isOneOf(PRESETS, next) && next !== preset) {
              editor.setPreset(next);
            }
          }}
          value={preset}
        >
          <SelectTrigger className="w-44" id={id}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {items.map((item) => (
              <SelectItem key={item.value} value={item.value}>
                {item.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      <PresetControls editor={editor} fields={fields} preset={preset} />
      {preset === "monthly" && (single(fields.day) ?? 1) > 28 ? (
        <p className="text-muted-foreground text-xs">{scheduleBuilderText("skipped")}</p>
      ) : null}
    </div>
  );
}
