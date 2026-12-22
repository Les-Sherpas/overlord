/**
 * The schedule editor's builder: a preset (every N minutes, hourly, daily, weekly, monthly) with the few controls it
 * needs, or Custom with a picker for each of the five fields. Every control rewrites the editor's text; a text the
 * builder cannot show says so and sends the reader to Advanced.
 */

import {
  FIELD_RANGE,
  type Field,
  type FieldName,
  type Fields,
  PRESETS,
  type PresetId,
  parseTime,
  single,
  timeText,
  withValues,
} from "@overlord/core/schedules/cronFields";
import type { ScheduleEditorState } from "@overlord/core/schedules/useCronEditor";
import { useId, useState } from "react";
import { Input } from "@/components/atoms/Input";
import { Label } from "@/components/atoms/Label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";
import { ToggleGroup, ToggleGroupItem } from "@/components/atoms/ToggleGroup";
import { isOneOf } from "@/lib/oneOf";

const WEEKDAYS: readonly (readonly [number, string])[] = [
  [1, "Mon"],
  [2, "Tue"],
  [3, "Wed"],
  [4, "Thu"],
  [5, "Fri"],
  [6, "Sat"],
  [0, "Sun"],
];

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

const LABELS: Readonly<Record<FieldName, { readonly name: string; readonly unit: string }>> = {
  day: { name: "Day of the month", unit: "days" },
  hour: { name: "Hour", unit: "hours" },
  minute: { name: "Minute", unit: "minutes" },
  month: { name: "Month", unit: "months" },
  weekday: { name: "Day of the week", unit: "days" },
};

/** A whole number in `min`..`max`: it keeps what is typed until the field rests, and writes only a valid number. */
function NumberField({
  describedBy,
  label,
  value,
  min,
  max,
  onCommit,
}: {
  readonly describedBy?: string;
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
      aria-describedby={describedBy}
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
      aria-label="Time of day"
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
  readonly options: readonly (readonly [number, string])[];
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

const CHIPS: Readonly<Record<FieldName, readonly (readonly [number, string])[]>> = {
  day: range(FIELD_RANGE.day.min, FIELD_RANGE.day.max),
  hour: range(FIELD_RANGE.hour.min, FIELD_RANGE.hour.max),
  minute: range(FIELD_RANGE.minute.min, FIELD_RANGE.minute.max),
  month: MONTHS.map((text, i) => [i + 1, text]),
  weekday: WEEKDAYS,
};

type Mode = "every" | "step" | "at";

const MODES: readonly { readonly id: Mode; readonly label: (unit: string) => string }[] = [
  { id: "every", label: (unit) => `Every ${unit.replace(/s$/u, "")}` },
  { id: "step", label: (unit) => `Every N ${unit}` },
  { id: "at", label: () => "Only at…" },
];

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
  const { name: title, unit } = LABELS[name];
  const items = MODES.map((m) => ({ label: m.label(unit), value: m.id }));
  return (
    <div className="flex flex-col gap-1.5" data-field={name}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <span className="w-32 shrink-0 text-muted-foreground text-xs">{title}</span>
        <Select
          items={items}
          onValueChange={(mode) => {
            if (
              isOneOf(
                MODES.map((m) => m.id),
                mode,
              ) &&
              mode !== field.kind
            ) {
              onChange(startOf(name, mode, field));
            }
          }}
          value={field.kind}
        >
          <SelectTrigger aria-label={`${title}: how often`} className="w-44" size="sm">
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
            label={`${title}: every N ${unit}`}
            max={FIELD_RANGE[name].max}
            min={1}
            onCommit={(step) => onChange({ kind: "step", step })}
            value={field.step}
          />
        ) : null}
      </div>
      {field.kind === "at" ? (
        <Chips
          label={`${title}: only at`}
          onChange={(values) => onChange(withValues(values, field))}
          options={CHIPS[name]}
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
      <span className="w-32 shrink-0 text-muted-foreground text-xs">At</span>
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
  const minuteDescription = useId();
  switch (preset) {
    case "minutes":
      return (
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm">Every</span>
          <NumberField
            describedBy={minuteDescription}
            label="Minute step"
            max={FIELD_RANGE.minute.max}
            min={1}
            onCommit={(step) => editor.setField("minute", { kind: "step", step })}
            value={fields.minute.kind === "step" ? fields.minute.step : 1}
          />
          <span className="text-sm" id={minuteDescription}>
            minutes from :00 each hour
          </span>
        </div>
      );
    case "hourly":
      return (
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm">At minute</span>
          <NumberField
            label="Minute of the hour"
            max={FIELD_RANGE.minute.max}
            min={FIELD_RANGE.minute.min}
            onCommit={(minute) => editor.setField("minute", { kind: "at", values: [minute] })}
            value={single(fields.minute) ?? 0}
          />
          <span className="text-sm">of every hour</span>
        </div>
      );
    case "daily":
      return <TimeRow editor={editor} fields={fields} />;
    case "weekly":
      return (
        <div className="flex flex-col gap-3">
          <Chips
            label="Days of the week"
            onChange={(values) => editor.setField("weekday", withValues(values, fields.weekday))}
            options={WEEKDAYS}
            values={fields.weekday.kind === "at" ? fields.weekday.values : []}
          />
          <TimeRow editor={editor} fields={fields} />
        </div>
      );
    case "monthly":
      return (
        <div className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-sm">On day</span>
            <NumberField
              label="Day of the month"
              max={FIELD_RANGE.day.max}
              min={FIELD_RANGE.day.min}
              onCommit={(day) => editor.setField("day", { kind: "at", values: [day] })}
              value={single(fields.day) ?? 1}
            />
            <span className="text-sm">of every month</span>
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
    return (
      <p className="text-muted-foreground text-sm">
        This schedule uses syntax the guided editor does not cover (names, several expressions, a
        macro). Edit it in Advanced.
      </p>
    );
  }
  const items = PRESETS.map((p) => ({ label: p.label, value: p.id }));
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
        <Label className="w-32 shrink-0 text-muted-foreground text-xs" htmlFor={id}>
          Repeat
        </Label>
        <Select
          items={items}
          onValueChange={(next) => {
            if (
              isOneOf(
                PRESETS.map((p) => p.id),
                next,
              ) &&
              next !== preset
            ) {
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
        <p className="text-muted-foreground text-xs">Months without that day are skipped.</p>
      ) : null}
    </div>
  );
}
