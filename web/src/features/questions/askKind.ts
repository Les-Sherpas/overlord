import type { AskJson } from "@overlord/api/client/types.gen";
import { peekAskDraft } from "@overlord/core/asks/drafts";
import { parseAsk } from "@overlord/core/asks/parseForm";
import { answered } from "@overlord/core/asks/reply";
import { askChoices, type QuickChoice } from "@overlord/core/home/needs";
import { askIsStale } from "@overlord/core/notes/lists";
import { plural } from "@/lib/plural";

const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

/**
 * The one-tap answers a list row carries: a plain choice of two or three short options (the ask's own labels), only
 * while the ask is neither urgent nor stale. An urgent or stale ask, and any card, is answered in its reader.
 */
export function inlineChoices(ask: AskJson, now: number): readonly QuickChoice[] | null {
  if (ask.card !== undefined || ask.urgent !== null || askIsStale(ask, now)) {
    return null;
  }
  return askChoices(ask);
}

/**
 * What kind of answer an ask takes, as its row says it: "Card · Install · Revise", "Triage · 3 of 7 answered" (from the
 * owner's draft), "Form · 4 questions", or the options of a plain choice ("Keep · Remove"). Never the ask's text.
 */
export function askKindLine(ask: AskJson, project: string): string {
  if (ask.card !== undefined) {
    return ["Card", ...ask.card.actions.map((action) => action.label)].join(" · ");
  }
  const parts = peekAskDraft(project, ask.id) ?? parseAsk(ask.html, { other: ask.call != null });
  const controls = parts.filter((part) => part.kind !== "prose" && part.kind !== "hidden");
  const cards = controls.filter((part) => part.kind === "card");
  if (cards.length > 0) {
    return `Triage · ${cards.filter(answered).length} of ${cards.length} answered`;
  }
  const choices = askChoices(ask);
  if (choices !== null) {
    return choices.map((choice) => choice.label).join(" · ");
  }
  return `Form · ${controls.length} ${plural(controls.length, "question", "questions")}`;
}

/** How long something has waited, in words for a warning: "1 day 3 hours", "5 hours", "less than an hour". */
export function waitedWords(at: string | null, now: number): string {
  const waited = at === null ? 0 : Math.max(0, now - Date.parse(at));
  const days = Math.floor(waited / DAY_MS);
  const hours = Math.floor((waited % DAY_MS) / HOUR_MS);
  const words = [
    days > 0 ? `${days} ${plural(days, "day", "days")}` : null,
    hours > 0 ? `${hours} ${plural(hours, "hour", "hours")}` : null,
  ].filter((word): word is string => word !== null);
  return words.length === 0 ? "less than an hour" : words.join(" ");
}
