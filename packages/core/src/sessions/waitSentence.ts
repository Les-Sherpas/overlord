/**
 * What a task waits on, as one plain sentence the Tasks page draws whole (it wraps, never cuts): "Waits for PR #30 on
 * oh-my-pi to merge (checks 5/6)", "Waits 20m, then Bob looks again (14m left)", "Waits for you: answer Bob's question".
 * Each sentence names who must act (`WaitActor`), so the page can group and tone by it, and a wait that cannot end by
 * itself says why (`stuck`): its target session is idle with nothing to wake it (overlordd's `will_not_fire`), its pull
 * request closed without merging. Derived only from overlordd's facts (`Subject.waiting`, the ticket's links, the
 * snapshot's tickets and sessions), never from the watcher.
 */

import type { BlockerJson, TableTicket, TaskLink, WaitingOn } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { instant, spanTwo } from "../time";
import { word } from "../vocab";
import { linkEndedUnmerged, repoName } from "./links";

/**
 * Who must act for the wait to end, in the order the page puts them: the owner first, then a pull request or its CI,
 * another task, another session, a timer, and what is none of these (a node, a task nobody holds yet).
 */
export const WAIT_ACTORS = ["you", "pr", "task", "session", "timer", "other"] as const;
export type WaitActor = (typeof WAIT_ACTORS)[number];

export type WaitSentence = {
  readonly actor: WaitActor;
  /** The wait in full, one sentence with no full stop. */
  readonly text: string;
  /** Why it cannot end by itself, `will not fire: Bob is idle (idle 5h 34m)`; null while it can. */
  readonly stuck: string | null;
  /** The ticket it waits behind, by slug: the sentence links to it. */
  readonly ticket: string | null;
  /** More on hover: a probe's description, who clears a card only a hand ends, overlordd's own sentence. */
  readonly hint: string | null;
};

/** What a sentence reads beyond the wait itself, shared by every row of one page. */
export type WaitContext = {
  readonly vocab: Vocab;
  /** The page's clock, epoch ms: a timer's time left counts from it. */
  readonly now: number;
  /** Every ticket's title by slug: a wait on another task names its title, never its slug. */
  readonly titles: ReadonlyMap<string, string>;
};

/** The page's wait context: every row's title by slug, and the clock. Built once per render of the page. */
export function waitContextOf(
  rows: readonly { readonly subject: { readonly slug: string; readonly title: string } }[],
  vocab: Vocab,
  now: number,
): WaitContext {
  return { now, titles: new Map(rows.map((r) => [r.subject.slug, r.subject.title])), vocab };
}

/** A ticket's own facts a sentence reads: its pull requests, the session holding it. */
type Scope = WaitContext & {
  readonly links: readonly TaskLink[];
  readonly session: string | null;
};

/** The session a sentence names: the ticket's own is "its session", never its name (no column names the session that runs it). */
function holderOf(name: string | null | undefined, ctx: Scope): string {
  return name === undefined || name === null || name === ctx.session ? "its session" : name;
}

/** `Les-Sherpas/oh-my-pi#30` split into its repository and number; null for anything else. */
function prRef(ref: string | null): { readonly repo: string; readonly pr: number } | null {
  const hash = ref?.lastIndexOf("#") ?? -1;
  if (ref === null || ref === undefined || hash < 1) {
    return null;
  }
  const pr = Number(ref.slice(hash + 1));
  return Number.isInteger(pr) ? { pr, repo: ref.slice(0, hash) } : null;
}

/** The link of `ref` among the ticket's own, matched case-blind on its repository and number. */
function linkOf(
  links: readonly TaskLink[],
  ref: { readonly repo: string; readonly pr: number },
): TaskLink | null {
  const repo = ref.repo.toLowerCase();
  return links.find((l) => l.pr === ref.pr && l.repo.toLowerCase() === repo) ?? null;
}

/** The ticket's newest pull request still to land: what a merge or CI wait with no reference is about. */
function newestOpenLink(links: readonly TaskLink[]): TaskLink | null {
  let newest: TaskLink | null = null;
  for (const l of links) {
    if (l.pr !== null && !linkEndedUnmerged(l) && l.state !== "merged") {
      if (newest === null || l.link > newest.link) {
        newest = l;
      }
    }
  }
  return newest;
}

/** `PR #30 on oh-my-pi`, or `its PR` with nothing to name. */
function prPhrase(ref: { readonly repo: string; readonly pr: number } | null): string {
  return ref === null ? "its PR" : `PR #${ref.pr} on ${repoName(ref.repo)}`;
}

/** ` (checks 5/6)` while a link's checks run, ` (checks failing)` once one failed, else nothing. */
function checksTail(link: TaskLink | null): string {
  if (link === null || linkEndedUnmerged(link)) {
    return "";
  }
  const { pass, pending, fail } = link.checks;
  if (fail.length > 0) {
    return ` (${fail.length} ${fail.length === 1 ? "check" : "checks"} failing)`;
  }
  const total = pass + pending;
  return pending > 0 && total > 0 ? ` (checks ${pass}/${total})` : "";
}

/** The ticket `slug` named by its title in quotes, else by its slug. */
function ticketName(slug: string, ctx: WaitContext): string {
  const title = ctx.titles.get(slug);
  return `${word(ctx.vocab, "ticket")} “${title ?? slug}”`;
}

function sentence(
  actor: WaitActor,
  text: string,
  extra: Partial<Omit<WaitSentence, "actor" | "text">> = {},
): WaitSentence {
  return { actor, hint: null, stuck: null, ticket: null, text, ...extra };
}

/** A timer card's sentence: a delay counted from when the card was raised, or a moment. */
function timeSentence(card: BlockerJson, ctx: Scope): WaitSentence {
  const ref = card.clears.ref;
  const holder = holderOf(card.session, ctx);
  const delay = ref === null ? null : /^(\d+)m$/u.exec(ref);
  const raised = instant(card.raised);
  if (delay !== null && delay[1] !== undefined && raised !== null) {
    const span = Number(delay[1]) * 60_000;
    const left = raised + span - ctx.now;
    const tail = left > 0 ? `${spanTwo(left)} left` : "due now";
    return sentence("timer", `Waits ${spanTwo(span)}, then ${holder} looks again (${tail})`);
  }
  const at = instant(ref);
  if (at !== null) {
    const tail = at > ctx.now ? `${spanTwo(at - ctx.now)} left` : "due now";
    return sentence(
      "timer",
      `Waits until ${new Date(at).toLocaleString("en", { dateStyle: "medium", timeStyle: "short" })}, then ${holder} looks again (${tail})`,
    );
  }
  return sentence("timer", `Waits for ${ref ?? "a moment"}, then ${holder} looks again`);
}

/** A probe card's sentence: the catalog's own conditions in words, any other by its title. */
function probeSentence(card: BlockerJson, ctx: Scope): WaitSentence {
  const probe = card.probe;
  const args = probe?.args ?? {};
  const name = probe?.name ?? card.clears.ref ?? "its probe";
  const stuck = card.will_not_fire ?? null;
  switch (name) {
    case "session-turn-started": {
      const text =
        args.session === undefined
          ? "Waits for a session to start a turn"
          : `Waits for ${args.session === ctx.session ? "its session" : `${args.session}'s session`} to start a turn`;
      return sentence("session", text, {
        hint: probe?.description ?? null,
        stuck: stuck === null ? null : `will not fire: ${stuck}`,
      });
    }
    case "ticket-closed": {
      const slug = args.ticket ?? null;
      return slug === null
        ? sentence("task", `Waits for another ${word(ctx.vocab, "ticket")} to close`)
        : sentence("task", `Waits for ${ticketName(slug, ctx)} to close`, { ticket: slug });
    }
    case "pr-merged":
    case "ci-green-on-head": {
      const ref = prRef(args.pr ?? null);
      const verb = name === "pr-merged" ? "to merge" : "to go green on its head";
      return sentence("pr", `Waits for ${prPhrase(ref)} ${verb}`);
    }
    case "slot-ready":
      return sentence("pr", `Waits for merge slot #${args.slot ?? "?"} to be ready`);
    default:
      break;
  }
  const title = probe?.title.trim() ?? "";
  const text =
    title === ""
      ? `Waits for probe ${name} to pass`
      : `Waits until ${title.charAt(0).toLowerCase()}${title.slice(1)}`;
  return sentence(card.owner === "user" ? "you" : "other", text, {
    hint: probe?.description || null,
    stuck: stuck === null ? null : `will not fire: ${stuck}`,
  });
}

/** A merge card's sentence, warning when the pull request it waits on closed without merging. */
function mergedSentence(card: BlockerJson, ctx: Scope): WaitSentence {
  const ref = prRef(card.clears.ref);
  const link = ref === null ? newestOpenLink(ctx.links) : linkOf(ctx.links, ref);
  const shown = ref ?? (link?.pr == null ? null : { pr: link.pr, repo: link.repo });
  const ended = link !== null && linkEndedUnmerged(link);
  return sentence("pr", `Waits for ${prPhrase(shown)} to merge${checksTail(link)}`, {
    stuck: ended ? `will not fire: #${link.pr} was closed without merging` : null,
  });
}

/** A Blockers card's sentence, by what clears it. */
function cardSentence(card: BlockerJson, ctx: Scope): WaitSentence {
  const ref = card.clears.ref;
  const session = holderOf(ref ?? card.session, ctx);
  if (card.kind === "wait" && card.owner === "user" && card.clears.kind === "live") {
    return sentence(
      "you",
      `Waits for you: upgrade overlord so ${ref?.slice(0, 7) ?? "its commit"} goes live`,
    );
  }
  switch (card.clears.kind) {
    case "checks": {
      const pr = prRef(ref);
      const link = pr === null ? newestOpenLink(ctx.links) : linkOf(ctx.links, pr);
      const shown = pr ?? (link?.pr == null ? null : { pr: link.pr, repo: link.repo });
      return sentence("pr", `Waits for checks on ${prPhrase(shown)} to finish${checksTail(link)}`);
    }
    case "trunk-checks":
      return sentence("pr", `Waits for checks on ${prPhrase(prRef(ref))}'s merge commit to finish`);
    case "run":
      return sentence("pr", `Waits for CI run ${ref?.split("/").at(-1) ?? ""} to finish`.trimEnd());
    case "merged":
      return mergedSentence(card, ctx);
    case "outside-pr":
      return sentence("pr", `Waits for ${prPhrase(prRef(ref))} to merge or close`);
    case "node":
      return sentence("other", `Waits for node ${ref ?? ""} to come online`.replace("  ", " "));
    case "live":
      return sentence(
        card.owner === "user" ? "you" : "other",
        `Waits for ${ref?.slice(0, 7) ?? "its commit"} to go live`,
      );
    case "time":
      return timeSentence(card, ctx);
    case "window":
      return sentence("timer", `Waits for the window ${ref ?? ""} to open`.replace("  ", " "));
    case "probe":
      return probeSentence(card, ctx);
    case "local-jobs":
      return sentence("session", `Waits for ${session}'s sub-agents and background jobs to finish`);
    case "task":
      return ref === null
        ? sentence("task", `Waits for another ${word(ctx.vocab, "ticket")} to close`)
        : sentence("task", `Waits for ${ticketName(ref, ctx)} to close`, { ticket: ref });
    case "moved-on":
      return sentence(
        "you",
        `Waits for you: the guard refused ${session}'s call; allow it, or ${session} moves on`,
      );
    case "declared":
      return sentence("session", `Waits for ${session} to record what it waits on`);
    case "declared-or-works":
      return sentence("session", `Waits for ${session} to record what it waits on, or work again`);
    case "moves":
      return sentence("session", `Waits for ${session} to take a turn again`);
    case "recovers":
      return sentence("session", `Waits for ${session}'s agent to run again`);
    case "provider":
      return sentence("session", `Waits for ${session}'s model provider to recover`);
    default:
      break;
  }
  // A card only a hand clears: what its session wrote it waits for, and whose call it is.
  const prose = card.prose.trim();
  const what = prose === "" ? "a step by hand" : prose;
  if (card.owner === "user" || card.clears.ref === "user") {
    return sentence("you", `Waits for you: ${what}`, {
      hint: card.done_button ? "Press Done once it is." : null,
    });
  }
  const owner = card.owner ?? word(ctx.vocab, "main-session");
  return sentence("other", `Waits for ${owner}: ${what}`);
}

/**
 * The sentence of what overlordd says a ticket waits on (`Subject.waiting`). A card says it from what clears it; every
 * other fact is named by its kind, with overlordd's own sentence as the hint.
 */
export function waitSentence(
  ticket: TableTicket,
  waiting: WaitingOn,
  ctx: WaitContext,
): WaitSentence {
  const scope: Scope = { ...ctx, links: ticket.links, session: ticket.session ?? null };
  if (waiting.card !== undefined) {
    return cardSentence(waiting.card, scope);
  }
  return factSentence(waiting, scope);
}

/** The sentence of a fact overlordd sent without a card: named by its kind, with its own sentence as the hint. */
function factSentence(waiting: WaitingOn, ctx: Scope): WaitSentence {
  const session = "its session";
  const hint = waiting.detail.trim() === "" ? null : waiting.detail;
  const link = newestOpenLink(ctx.links);
  const pr = link?.pr == null ? null : { pr: link.pr, repo: link.repo };
  const other = waiting.ticket ?? null;
  switch (waiting.kind) {
    case "unassigned":
      return sentence("other", "Waits to be given to a session", { hint });
    case "starting":
      return sentence("session", `Starts once ${session}'s current turn ends`, { hint });
    case "queued":
      return other === null
        ? sentence(
            "session",
            `Waits for ${session} to finish its current ${word(ctx.vocab, "ticket")}`,
            { hint },
          )
        : sentence("task", `Waits for ${session} to finish ${ticketName(other, ctx)} first`, {
            hint,
            ticket: other,
          });
    case "session_gone":
      return sentence("other", "Waits for a new session: its session is gone", { hint });
    case "blocker":
      return sentence("other", waiting.text, { hint });
    case "ask":
      return sentence("you", `Waits for you: answer ${session}'s question`, { hint });
    case "merge_awaits_user":
      return sentence("you", `Waits for you to approve merging ${prPhrase(pr)}`, { hint });
    case "rebase_needed":
      return sentence("pr", `Waits for ${session} to rebase ${prPhrase(pr)} onto its base`, {
        hint,
      });
    case "dep":
      return other === null
        ? sentence("task", `Waits for another ${word(ctx.vocab, "ticket")} to close`, { hint })
        : sentence("task", `Waits for ${ticketName(other, ctx)} to close`, { hint, ticket: other });
    case "ci_failing":
      return sentence("pr", `Waits for ${session} to fix the failing checks on ${prPhrase(pr)}`, {
        hint,
      });
    case "ci_running":
      return sentence("pr", `Waits for checks on ${prPhrase(pr)} to finish${checksTail(link)}`, {
        hint,
      });
    case "merge_preparing":
      return sentence("pr", `Waits for ${session} to mark ${prPhrase(pr)} ready to merge`, {
        hint,
      });
    case "merge_call":
      return sentence("pr", `Waits for its merge call: ${prPhrase(pr)} is ready`, { hint });
    case "merge_called":
      return sentence("pr", `Waits for overlord to land ${prPhrase(pr)}`, { hint });
    case "merge_expired":
      return sentence(
        "pr",
        `Waits for ${session} to requeue ${prPhrase(pr)}: its merge call ran out`,
        {
          hint,
        },
      );
    case "base_busy":
      return other === null
        ? sentence("pr", `Waits for another merge on its base to land first`, { hint })
        : sentence("pr", `Waits for ${ticketName(other, ctx)} to merge first`, {
            hint,
            ticket: other,
          });
    case "unknown":
      return sentence(
        "other",
        `Nothing recorded that it waits on: ask ${session} where it stands`,
        { hint },
      );
    default:
      return waiting.kind satisfies never;
  }
}
