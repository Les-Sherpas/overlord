/**
 * The weekly: the chantiers in progress and the steps done in one week, read from `GET /chantiers` (the chantiers file's
 * `- [~]` steps, the done file's `- [x]` ones dated ` · fait 17/12`), and the same as Markdown to paste into a doc. A
 * week ends on `week_start` and starts on the one before: a step done on that day counts in the week that ends on it.
 */
import type { ChantiersView } from "@overlord/api/client/types.gen";
import { locale } from "../i18n/language";
import { weeklyText } from "./weekly.i18n";

const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];

/** A week: the local midnight of its first day, the day after `start`'s weekday, and of its last, `end`. */
export type Week = { readonly start: Date; readonly end: Date };

/** A chantier's steps in the weekly, as plain words. */
export type WeeklyChantier = { readonly title: string; readonly steps: readonly string[] };

export type Weekly = {
  readonly week: Week;
  /** Whether it is the week that holds today: only then are the steps in progress known. */
  readonly current: boolean;
  readonly doing: readonly WeeklyChantier[];
  readonly done: readonly WeeklyChantier[];
};

function midnight(at: Date): Date {
  return new Date(at.getFullYear(), at.getMonth(), at.getDate());
}

function addDays(day: Date, days: number): Date {
  return new Date(day.getFullYear(), day.getMonth(), day.getDate() + days);
}

/**
 * The week `offset` weeks before the one that holds `now` (0: that one). It ends on the next `weekStart` day on or
 * after today and begins the day after the one a week before; an unknown day reads as Wednesday.
 */
export function weekOf(now: number, weekStart: string, offset: number): Week {
  const today = midnight(new Date(now));
  const day = WEEKDAYS.indexOf(weekStart);
  const target = day === -1 ? 3 : day;
  const thisEnd = addDays(today, (target - today.getDay() + 7) % 7);
  const end = addDays(thisEnd, -7 * offset);
  return { end, start: addDays(end, -6) };
}

/**
 * The day `day/month` names, in the latest year where it is not after `now`'s day: `JJ/MM` carries no year, and a step
 * is never done in the future. Null for a date no year holds (31/02).
 */
export function dayMonthOn(day: number, month: number, now: number): Date | null {
  const today = midnight(new Date(now));
  // Eight years back reaches a 29/02 from any year.
  for (let year = today.getFullYear(); year > today.getFullYear() - 8; year--) {
    const date = new Date(year, month - 1, day);
    if (date.getMonth() === month - 1 && date.getDate() === day && date <= today) {
      return date;
    }
  }
  return null;
}

const DONE_DATE = /·\s*fait\s+(\d{1,2})\/(\d{1,2})/g;

/** The day a done step says it was done (its last ` · fait 17/12`), null when it says none. */
export function doneOn(text: string, now: number): Date | null {
  const last = [...text.matchAll(DONE_DATE)].at(-1);
  return last === undefined ? null : dayMonthOn(Number(last[1]), Number(last[2]), now);
}

/** A step's words without what the files track for themselves: its ticket, `(créé …)`, `· en cours …` and `· fait …`. */
export function stepWords(text: string): string {
  return text
    .replace(/\[ticket:[^\]]*\]/g, "")
    .replace(/\(créé\s+\d{1,2}\/\d{1,2}\)/g, "")
    .replace(/·\s*(en cours|fait)\s+\d{1,2}\/\d{1,2}/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** The weekly of the week `offset` weeks back from the one holding `now`. */
export function weekly(view: ChantiersView, now: number, offset: number): Weekly {
  const week = weekOf(now, view.week_start, offset);
  const current = offset === 0;
  const doing = current
    ? view.chantiers
        .map((c) => ({
          steps: c.steps
            .filter((s) => s.state === "doing")
            .map((s) => {
              const words = stepWords(s.text);
              return s.percent === undefined ? words : `${words} · ${s.percent}%`;
            }),
          title: c.title,
        }))
        .filter((c) => c.steps.length > 0)
    : [];
  const done = view.done
    .map((c) => ({
      steps: c.steps
        .filter((text) => {
          const on = doneOn(text, now);
          return on !== null && on >= week.start && on <= week.end;
        })
        .map(stepWords),
      title: c.title,
    }))
    .filter((c) => c.steps.length > 0);
  return { current, doing, done, week };
}

/** `Thu 11 Dec – Wed 17 Dec`: English reads its days day first, as `en-GB` writes them. */
export function weekLabel(week: Week): string {
  const at = locale();
  const day = new Intl.DateTimeFormat(at === "en" ? "en-GB" : at, {
    day: "numeric",
    month: "short",
    weekday: "short",
  });
  return `${day.format(week.start)} – ${day.format(week.end)}`;
}

function block(heading: string, chantiers: readonly WeeklyChantier[], empty: string): string {
  const body =
    chantiers.length === 0
      ? [empty]
      : chantiers.flatMap((c) => [`### ${c.title}`, ...c.steps.map((s) => `- ${s}`), ""]);
  return [`## ${heading}`, "", ...body].join("\n").trimEnd();
}

/** The weekly as Markdown: a `##` per block, a `###` per chantier, a `-` per step. */
export function weeklyMarkdown(report: Weekly): string {
  const blocks = [
    ...(report.current
      ? [block(weeklyText("doingHeading"), report.doing, weeklyText("nothingDoing"))]
      : []),
    block(
      weeklyText("doneHeadingOf", { week: weekLabel(report.week) }),
      report.done,
      weeklyText("nothingDone"),
    ),
  ];
  return `${blocks.join("\n\n")}\n`;
}
