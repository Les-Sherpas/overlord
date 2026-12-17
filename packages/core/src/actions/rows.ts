import type { ActionsDueView, AskJson, PinView } from "@overlord/api/client/types.gen";
import { artifactOfPin } from "../artifacts/pins";
import { plainLine } from "../markdown/plainLine";
import { webLink } from "../messages/rows";

/** Where an action comes from. */
export type ActionSource = "pin" | "lavish" | "ask" | "pr" | "legacy";

/**
 * How critical an action is, most first: 0 money, production or minors (a critical pin, or words that say so); 1 a
 * deadline within `SOON_S` or past; 2 a session blocked on the user's answer; 3 the rest; 4 a legacy line whose linked
 * pull request or issue is merged or closed (probably done).
 */
export type ActionRank = 0 | 1 | 2 | 3 | 4;

export const RANK_LABELS: Readonly<Record<ActionRank, string>> = {
  0: "Money, production, minors",
  1: "Deadline soon",
  2: "Sessions waiting on you",
  3: "The rest",
  4: "Probably done",
};

/** A deadline this close, or past, makes an action pressing: three days. */
export const SOON_S = 3 * 86_400;

/**
 * Words that put an action on money, production or minors' data, French and English as the lists are written. Matched
 * on word starts, any case.
 */
const CRITICAL_WORDS =
  /(€|\$|\b(?:factur|invoice|rembours|refund|paiement|payment|billing|stripe|urssaf|impay|virement|prod\b|production|mep\b|hotfix|incident|panne|outage|mineur|minor|rgpd|gdpr))/iu;

/** One row of the Actions page. */
export type ActionRow = {
  readonly id: string;
  readonly source: ActionSource;
  readonly what: string;
  /** Why it is the user's: who asked, or what the line says it waits on. */
  readonly why: string;
  readonly rank: ActionRank;
  /** The deadline as written; null without one. */
  readonly deadline: string | null;
  /** The deadline's instant, epoch seconds; null without one. */
  readonly dueTs: number | null;
  /** When it started waiting, epoch seconds; null when unknown. */
  readonly sinceTs: number | null;
  /** An outside link (GitHub, Slack, Gmail); null for none. */
  readonly href: string | null;
  /** The pin it is, for its Done and Snooze; null for any other source. */
  readonly pin: PinView | null;
  /** The artifact a Lavish row opens in the dock; null for any other. */
  readonly artifact: string | null;
  /** The session an ask waits in; null for any other. */
  readonly session: string | null;
};

const seconds = (iso: string | null): number | null => {
  if (iso === null) {
    return null;
  }
  const ms = Date.parse(iso);
  return Number.isNaN(ms) ? null : ms / 1000;
};

/** An ask's question as one plain line: its HTML's text. */
export function askText(html: string): string {
  return html
    .replace(/<[^>]*>/gu, " ")
    .replace(/&nbsp;/gu, " ")
    .replace(/&amp;/gu, "&")
    .replace(/&lt;/gu, "<")
    .replace(/&gt;/gu, ">")
    .replace(/&#39;|&apos;/gu, "'")
    .replace(/&quot;/gu, '"')
    .replace(/\s+/gu, " ")
    .trim();
}

/** The rank of an action from its words, its deadline and whether a session is blocked on it. */
export function rankOf(
  text: string,
  dueTs: number | null,
  now: number,
  { critical = false, blocking = false, done = false } = {},
): ActionRank {
  if (done) {
    return 4;
  }
  if (critical || CRITICAL_WORDS.test(text)) {
    return 0;
  }
  if (dueTs !== null && dueTs - now <= SOON_S) {
    return 1;
  }
  return blocking ? 2 : 3;
}

const KIND_WORDS: Readonly<Record<string, string>> = {
  approuver: "to approve",
  décider: "to decide",
  envoyer: "to send",
  faire: "to do",
};

/**
 * Every action waiting on the user, one list: the open pins (a published artifact's pin is a Lavish decision), the
 * sessions' open asks, the pull requests waiting on their review or assigned to them, and the legacy list's lines. `now`
 * in epoch seconds.
 */
export function actionRows(
  pins: readonly PinView[],
  asks: readonly AskJson[],
  due: ActionsDueView | undefined,
  now: number,
): ActionRow[] {
  const rows: ActionRow[] = [];
  for (const pin of pins) {
    const artifact = artifactOfPin(pin);
    const what = plainLine(pin.title);
    rows.push({
      artifact,
      deadline: null,
      dueTs: null,
      href: artifact === null ? webLink(pin.links[0] ?? null) : null,
      id: `pin:${pin.id}`,
      pin,
      rank: rankOf(`${what} ${pin.text}`, null, now, { critical: pin.level === "CRITICAL" }),
      session: null,
      sinceTs: seconds(pin.created),
      source: artifact === null ? "pin" : "lavish",
      what,
      why: artifact === null ? "Kept in mind for you" : "A Lavish page waits on your decision",
    });
  }
  for (const ask of asks) {
    const what = askText(ask.html);
    rows.push({
      artifact: null,
      deadline: null,
      dueTs: null,
      href: null,
      id: `ask:${ask.id}`,
      pin: null,
      rank: rankOf(what, null, now, { blocking: true }),
      session: ask.session,
      sinceTs: seconds(ask.created),
      source: "ask",
      what,
      why: `${ask.session} waits on your answer`,
    });
  }
  for (const pr of due?.prs ?? []) {
    const repo = pr.repo.split("/").at(-1) ?? pr.repo;
    rows.push({
      artifact: null,
      deadline: null,
      dueTs: null,
      href: webLink(pr.url),
      id: `pr:${pr.url}`,
      pin: null,
      rank: rankOf(pr.title, null, now),
      session: null,
      sinceTs: pr.created_ts,
      source: "pr",
      what: `${repo}#${pr.number} ${pr.title}`,
      why: [
        pr.reasons.includes("review") ? "your review is requested" : null,
        pr.reasons.includes("assigned") ? "assigned to you" : null,
        pr.author === "" ? null : `by ${pr.author}`,
      ]
        .filter((p) => p !== null)
        .join(" · "),
    });
  }
  for (const [i, line] of (due?.legacy ?? []).entries()) {
    const href = webLink(line.link);
    rows.push({
      artifact: null,
      deadline: line.deadline,
      dueTs: line.due_ts,
      href,
      id: `legacy:${i}`,
      pin: null,
      rank: rankOf(line.what, line.due_ts, now, { done: line.probably_done }),
      session: null,
      sinceTs: line.created_ts,
      source: "legacy",
      what: line.what,
      why: [
        `a-toi.md, ${KIND_WORDS[line.kind] ?? line.kind}`,
        line.probably_done ? `link ${line.link_state?.toLowerCase() ?? "closed"}` : null,
        href === null && line.link !== null ? line.link : null,
      ]
        .filter((p) => p !== null)
        .join(" · "),
    });
  }
  return rows.toSorted(compareActions);
}

/** Most critical first; then the nearest deadline (none last); then the one waiting longest (unknown last). */
export function compareActions(a: ActionRow, b: ActionRow): number {
  const last = Number.POSITIVE_INFINITY;
  return (
    a.rank - b.rank ||
    (a.dueTs ?? last) - (b.dueTs ?? last) ||
    (a.sinceTs ?? last) - (b.sinceTs ?? last) ||
    a.id.localeCompare(b.id)
  );
}

/** How long a snooze hides a pin: a day. */
export const SNOOZE_S = 86_400;

/** The rows a snooze does not hide at `now`: `snoozed` maps a row's id to the epoch second its snooze ends. */
export function unsnoozed(
  rows: readonly ActionRow[],
  snoozed: Readonly<Record<string, number>>,
  now: number,
): ActionRow[] {
  return rows.filter((r) => (snoozed[r.id] ?? 0) <= now);
}
