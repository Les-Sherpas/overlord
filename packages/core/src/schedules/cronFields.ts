/**
 * A single five-field crontab expression as the schedule builder edits it: each field is every value, every Nth value
 * or a list of values. An expression the builder cannot show (names, `L`, `#`, `W`, `?`, a range with a step, several
 * expressions joined by `;`, a macro) has no `Fields`: it is edited as text only.
 */

export type FieldName = "minute" | "hour" | "day" | "month" | "weekday";

export type Field =
  | { readonly kind: "every" }
  | { readonly kind: "step"; readonly step: number }
  /** At least one value, ascending, no duplicates. */
  | { readonly kind: "at"; readonly values: readonly number[] };

export type Fields = Readonly<Record<FieldName, Field>>;

/** The fields in the order a crontab writes them. */
export const FIELD_NAMES: readonly FieldName[] = ["minute", "hour", "day", "month", "weekday"];

/** Each field's values, as the server's crontab reads them: weekday 0 and 7 are Sunday, kept as 0 here. */
export const FIELD_RANGE: Readonly<
  Record<FieldName, { readonly min: number; readonly max: number }>
> = {
  day: { max: 31, min: 1 },
  hour: { max: 23, min: 0 },
  minute: { max: 59, min: 0 },
  month: { max: 12, min: 1 },
  weekday: { max: 6, min: 0 },
};

const EVERY: Field = { kind: "every" };

/** Every minute of every day: the fields a builder starts from when the text holds none. */
export const EVERY_MINUTE: Fields = {
  day: EVERY,
  hour: EVERY,
  minute: EVERY,
  month: EVERY,
  weekday: EVERY,
};

const NUMBER = /^\d+$/u;
const STEP = /^\*\/(\d+)$/u;
const RANGE = /^(\d+)-(\d+)$/u;

/** Weekday 7 is Sunday, kept as 0 so one day has one value. */
function normalised(name: FieldName, n: number): number {
  return name === "weekday" && n === 7 ? 0 : n;
}

/** The values one list item names (`5` or `1-5`), or null for anything else. */
function itemValues(name: FieldName, item: string): number[] | null {
  const top = name === "weekday" ? 7 : FIELD_RANGE[name].max;
  const fits = (n: number) => n >= FIELD_RANGE[name].min && n <= top;
  if (NUMBER.test(item)) {
    const n = Number(item);
    return fits(n) ? [normalised(name, n)] : null;
  }
  const range = RANGE.exec(item);
  if (range === null) {
    return null;
  }
  const from = Number(range[1]);
  const to = Number(range[2]);
  if (!(fits(from) && fits(to)) || from > to) {
    return null;
  }
  return Array.from({ length: to - from + 1 }, (_, i) => normalised(name, from + i));
}

function parseField(name: FieldName, text: string): Field | null {
  if (text === "*") {
    return EVERY;
  }
  const step = STEP.exec(text);
  if (step !== null) {
    const n = Number(step[1]);
    return n >= 1 && n <= FIELD_RANGE[name].max ? { kind: "step", step: n } : null;
  }
  const values: number[] = [];
  for (const item of text.split(",")) {
    const found = itemValues(name, item);
    if (found === null) {
      return null;
    }
    values.push(...found);
  }
  return { kind: "at", values: [...new Set(values)].sort((a, b) => a - b) };
}

/** The builder's view of `expression`; null when it holds anything the builder does not show. */
export function parseFields(expression: string): Fields | null {
  const parts = expression.trim().split(/\s+/u);
  if (parts.length !== FIELD_NAMES.length) {
    return null;
  }
  const out: Partial<Record<FieldName, Field>> = {};
  for (const [i, name] of FIELD_NAMES.entries()) {
    const field = parseField(name, parts[i] ?? "");
    if (field === null) {
      return null;
    }
    out[name] = field;
  }
  return out as Fields;
}

/** Ascending values with every run of three or more written as a range: `1,2,3,4,5` → `1-5`. */
function listText(values: readonly number[]): string {
  const items: string[] = [];
  let start = 0;
  while (start < values.length) {
    let end = start;
    while (end + 1 < values.length && (values[end + 1] ?? 0) === (values[end] ?? 0) + 1) {
      end += 1;
    }
    if (end - start >= 2) {
      items.push(`${values[start]}-${values[end]}`);
    } else {
      items.push(...values.slice(start, end + 1).map(String));
    }
    start = end + 1;
  }
  return items.join(",");
}

function fieldText(field: Field): string {
  switch (field.kind) {
    case "every":
      return "*";
    case "step":
      return field.step === 1 ? "*" : `*/${field.step}`;
    case "at":
      return listText(field.values);
  }
}

/** The expression `fields` write. */
export function buildExpression(fields: Fields): string {
  return FIELD_NAMES.map((name) => fieldText(fields[name])).join(" ");
}

/** The field with `values` ticked: ascending, deduplicated, and never empty (the last value stays). */
export function withValues(values: readonly number[], fallback: Field): Field {
  const unique = [...new Set(values)].sort((a, b) => a - b);
  return unique.length === 0 ? fallback : { kind: "at", values: unique };
}

/** The one value a field names, else null. */
export function single(field: Field): number | null {
  return field.kind === "at" && field.values.length === 1 ? (field.values[0] ?? null) : null;
}

export type PresetId = "minutes" | "hourly" | "daily" | "weekly" | "monthly" | "custom";

export const PRESETS: readonly { readonly id: PresetId; readonly label: string }[] = [
  { id: "minutes", label: "Every N minutes" },
  { id: "hourly", label: "Hourly" },
  { id: "daily", label: "Daily" },
  { id: "weekly", label: "Weekly" },
  { id: "monthly", label: "Monthly" },
  { id: "custom", label: "Custom" },
];

const isEvery = (f: Field) => f.kind === "every";

/** The preset whose controls say these fields completely; `custom` when none does. */
export function presetOf(f: Fields): PresetId {
  const rest = (...names: FieldName[]) => names.every((n) => isEvery(f[n]));
  const timed = single(f.minute) !== null && single(f.hour) !== null;
  if ((f.minute.kind === "step" || isEvery(f.minute)) && rest("hour", "day", "month", "weekday")) {
    return "minutes";
  }
  if (single(f.minute) !== null && rest("hour", "day", "month", "weekday")) {
    return "hourly";
  }
  if (timed && rest("day", "month", "weekday")) {
    return "daily";
  }
  if (timed && f.weekday.kind === "at" && rest("day", "month")) {
    return "weekly";
  }
  if (timed && single(f.day) !== null && rest("month", "weekday")) {
    return "monthly";
  }
  return "custom";
}

function singleOr(field: Field, fallback: number): Field {
  return { kind: "at", values: [single(field) ?? fallback] };
}

/** The fields of `preset` reached from `from`: the time of day and the day it already names are kept. */
export function fieldsFor(preset: PresetId, from: Fields): Fields {
  const base = EVERY_MINUTE;
  const time = { hour: singleOr(from.hour, 9), minute: singleOr(from.minute, 0) };
  switch (preset) {
    case "minutes":
      return {
        ...base,
        minute: from.minute.kind === "step" ? from.minute : { kind: "step", step: 15 },
      };
    case "hourly":
      return { ...base, minute: time.minute };
    case "daily":
      return { ...base, ...time };
    case "weekly":
      return {
        ...base,
        ...time,
        weekday: from.weekday.kind === "at" ? from.weekday : { kind: "at", values: [1] },
      };
    case "monthly":
      return { ...base, ...time, day: singleOr(from.day, 1) };
    case "custom":
      return from;
  }
}

/** `HH:MM` as a time input holds it. */
export function timeText(hour: number, minute: number): string {
  return `${String(hour).padStart(2, "0")}:${String(minute).padStart(2, "0")}`;
}

/** The hour and minute of `HH:MM`, or null while a time input is cleared or incomplete. */
export function parseTime(text: string): { readonly hour: number; readonly minute: number } | null {
  const match = /^(\d{2}):(\d{2})$/u.exec(text);
  if (match === null) {
    return null;
  }
  const hour = Number(match[1]);
  const minute = Number(match[2]);
  return hour <= FIELD_RANGE.hour.max && minute <= FIELD_RANGE.minute.max ? { hour, minute } : null;
}
