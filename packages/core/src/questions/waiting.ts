import type { AskJson, Snapshot } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { type UserApprovalCard, userApprovalCards } from "../approvals/approvals";
import { type AskPart, askSummary, parseAsk } from "../asks/parseForm";
import { type ApprovalCardView, approvalCards } from "../node/approval";
import { word } from "../vocab";

/** The names of the workspace's sessions, its main session's included: whose asks and approvals wait on the owner. */
export function workspaceSessions(panel: Snapshot): string[] {
  const names = (panel.table.sessions ?? []).map((s) => s.name);
  const main = panel.table.workspace.main ?? null;
  return main === null || names.includes(main) ? names : [...names, main];
}

/**
 * The part of a parsed ask a reader shows as its title instead of in the body: the first visible part when it is prose,
 * else -1 (a form opening on a field keeps every part in the body). `parts` is `parseAsk(html)`.
 */
export function headlinePartIndex(parts: readonly AskPart[]): number {
  const at = parts.findIndex((part) => part.kind !== "hidden");
  return at >= 0 && parts[at]?.kind === "prose" ? at : -1;
}

/** An ask's title for a reader: its first paragraph (`headlinePartIndex`), else its whole prose as `askProse` says it. */
export function askHeadline(html: string): string {
  const parts = parseAsk(html);
  const part = parts[headlinePartIndex(parts)];
  return part?.kind === "prose" ? part.text : askProse(html);
}

/**
 * An ask's question in prose only, its paragraphs joined by " · ": the fields it asks are the dialog's to show. A form
 * with no prose at all says its first field's label instead, so the row never reads empty.
 */
export function askProse(html: string): string {
  const parts = parseAsk(html).filter((part) => part.kind !== "hidden");
  const prose = parts.flatMap((part) => (part.kind === "prose" ? [part.text] : []));
  if (prose.length > 0) {
    return prose.join(" · ");
  }
  const [first] = parts;
  return first === undefined || first.kind === "prose" ? "" : first.label;
}

/** An ask in one line: a question's title, else the form's summary (`askSummary`). */
export function askLine(ask: Pick<AskJson, "html" | "question">): string {
  return ask.question?.title ?? askSummary(ask.html);
}

/** When an ask was asked, for sorting: an ask of unknown age after every dated one. */
function askedAt(ask: AskJson): number {
  const at = ask.created === null ? Number.NaN : Date.parse(ask.created);
  return Number.isNaN(at) ? Number.POSITIVE_INFINITY : at;
}

/** Every open ask, the main session's first, then the others, each oldest first: the order they waited in. */
export function questionAsks(asks: readonly AskJson[], main: string | null): AskJson[] {
  return asks.toSorted(
    (a, b) =>
      Number(b.session === main) - Number(a.session === main) ||
      askedAt(a) - askedAt(b) ||
      a.id - b.id,
  );
}

/**
 * Who asks, as a row names them: the main session by the vocabulary's word, any other by its name, then the ticket it
 * held when it asked ("Ann · billing-v2") when `slug` says one.
 */
export function askerName(
  session: string,
  main: string | null,
  vocab: Vocab,
  slug: string | null = null,
): string {
  const who = session === main ? word(vocab, "main-session", { sentence: true }) : session;
  return slug === null ? who : `${who} · ${slug}`;
}

/** The question cut short for a button's name, so each one says which question it acts on. */
export function excerpt(text: string): string {
  if (text.length <= 48) {
    return text;
  }
  const cut = text.slice(0, 47);
  const space = cut.lastIndexOf(" ");
  return `${(space > 24 ? cut.slice(0, space) : cut).trimEnd()}…`;
}

/** Past a day, a question's age turns warn: it has waited long. */
const STALE_MS = 86_400_000;

/** Whether `ask` has waited past a day, against `now`. */
export function askIsStale(ask: Pick<AskJson, "created">, now: number): boolean {
  return ask.created !== null && now - Date.parse(ask.created) >= STALE_MS;
}

/** An ask's `%` handle: `Q` and its id. */
export function askRef(ask: Pick<AskJson, "id">): string {
  return `Q${ask.id}`;
}

/** A user approval's `%` handle: `A` and its id. */
export function userApprovalRef(card: Pick<UserApprovalCard, "id">): string {
  return `A${card.id}`;
}

/** A node approval's `%` handle: `A` and the request id the node minted (`ap_…`), never a bare number. */
export function nodeApprovalRef(card: Pick<ApprovalCardView, "request">): string {
  return `A${card.request}`;
}

/** What waits on the owner as a question: open asks, then the user approvals, then the nodes' approvals. */
export type QuestionsWaiting = {
  readonly asks: readonly AskJson[];
  readonly users: readonly UserApprovalCard[];
  readonly nodes: readonly ApprovalCardView[];
  /** When each approval was requested, by its `%` handle. */
  readonly requested: ReadonlyMap<string, string>;
  readonly count: number;
  /** The count's word: the vocabulary's for asks while only asks wait, else "item" or "items". */
  readonly label: string;
};

/** What waits on the owner in `panel`'s workspace, with every approval `users` and `nodes` hold. */
export function questionsWaiting({
  panel,
  project,
  main,
  users,
  nodes,
}: {
  readonly panel: Snapshot;
  readonly project: string;
  readonly main: string | null;
  readonly users: Parameters<typeof userApprovalCards>[0];
  readonly nodes: Parameters<typeof approvalCards>[0];
}): QuestionsWaiting {
  const sessions = workspaceSessions(panel);
  const asks = questionAsks(panel.asks, main);
  const userCards = userApprovalCards(users, { project, sessions });
  const requestedAt = new Map(nodes.map((a) => [a.request, a.requested]));
  const nodeCards = approvalCards(nodes, sessions).toSorted((a, b) =>
    (requestedAt.get(a.request) ?? "").localeCompare(requestedAt.get(b.request) ?? ""),
  );
  const count = asks.length + userCards.length + nodeCards.length;
  const requested = new Map<string, string>([
    ...users.map((a): [string, string] => [userApprovalRef(a), a.requested]),
    ...nodes.map((a): [string, string] => [nodeApprovalRef(a), a.requested]),
  ]);
  return {
    asks,
    count,
    label:
      count === asks.length ? word(panel.vocab, "ask", { count }) : count === 1 ? "item" : "items",
    nodes: nodeCards,
    requested,
    users: userCards,
  };
}
