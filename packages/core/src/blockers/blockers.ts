import {
  postApiBlockersByIdAllow,
  postApiBlockersByIdClear,
  postApiGuardGrantsByIdRevoke,
} from "@overlord/api/client/sdk.gen";
import type {
  AllowScope,
  BlockerJson,
  ClearsJson,
  RuleGrant,
} from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";
import type { Remedy } from "@overlord/core/workspace/alerts";

/** A card's tone, worst first: red (broken), amber (a refusing rule), blue (a wait or a park). */
export type BlockerTone = "danger" | "warn" | "info";

const TONES: readonly BlockerTone[] = ["danger", "warn", "info"];

/**
 * What a card says when its condition cannot fire now (`will_not_fire`, e.g. a wait on the turn of a session that is idle
 * with nothing to wake it): `will not fire: Bob is idle`. Null while it can fire.
 */
export function willNotFireLabel(b: Pick<BlockerJson, "will_not_fire">): string | null {
  return b.will_not_fire === null ? null : `will not fire: ${b.will_not_fire}`;
}

/** The tone a card draws in; a tone the server newly invents reads as the quietest. */
export function toneOf(b: Pick<BlockerJson, "tone">): BlockerTone {
  return TONES.find((tone) => tone === b.tone) ?? "info";
}

/** The worst tone among `blockers`, null when there are none: the Blockers button's colour. */
export function worstTone(blockers: readonly Pick<BlockerJson, "tone">[]): BlockerTone | null {
  const worst = blockers.map(toneOf).sort((a, b) => TONES.indexOf(a) - TONES.indexOf(b))[0];
  return worst ?? null;
}

function raisedAt(b: Pick<BlockerJson, "raised">): number {
  const at = Date.parse(b.raised);
  return Number.isNaN(at) ? Number.POSITIVE_INFINITY : at;
}

/** Every open card and link in one list, oldest first (the order they waited in); an undated one last. */
export function sortBlockers(blockers: readonly BlockerJson[]): BlockerJson[] {
  return blockers.toSorted((a, b) => raisedAt(a) - raisedAt(b) || a.id.localeCompare(b.id));
}

/** The chip's words for a card's kind. */
export function kindLabel(b: Pick<BlockerJson, "kind" | "name">): string {
  switch (b.kind) {
    case "wait-task":
      return "waits on task";
    case "wait":
      return b.name.startsWith("probe:") ? "waits: probe" : b.name.replace(/^wait-/u, "waits: ");
    case "parked":
      return "parked";
    case "rule":
      return "blocked by rule";
    case "broken-infra":
      return "broken: infra";
    case "broken-agent":
      return "broken: agent";
    default:
      return b.kind;
  }
}

/** `o/r#304` as `#304`, the way a pin names its pull request. */
function prNumber(ref: string): string {
  return `#${ref.split("#").at(-1) ?? ref}`;
}

/**
 * What ends a card by itself, as its line says after "clears when": `checks on #304 finish`, `#304 merges`,
 * `job db-migration closes`. Null for a card nothing machine-checked ends: it "clears only by hand".
 */
export function clearsLabel(clears: ClearsJson, vocab: Vocab): string | null {
  const ref = clears.ref;
  const session = ref ?? "the session";
  switch (clears.kind) {
    case "checks":
      return ref === null ? "the PR's checks finish" : `checks on ${prNumber(ref)} finish`;
    case "trunk-checks":
      return ref === null
        ? "checks on the merge commit finish"
        : `checks on ${prNumber(ref)}'s merge commit finish`;
    case "run":
      return ref === null ? "the Actions run finishes" : `run ${ref.split("/").at(-1)} finishes`;
    case "merged":
      return ref === null ? "the PRs merge" : `${prNumber(ref)} merges`;
    case "outside-pr":
      return `${ref ?? "the PR"} merges or closes`;
    case "node":
      return ref === null ? "the node is online" : `node ${ref} is online`;
    case "live":
      return `${ref === null ? "the commit" : ref.slice(0, 7)} is live`;
    case "time":
      return `${ref ?? "the time"} passes`;
    case "window":
      return ref === null ? "the window opens" : `the window ${ref} opens`;
    case "probe":
      return ref === null ? "the probe passes" : `probe ${ref} passes`;
    case "local-jobs":
      return `${session}'s sub-agents and background jobs settle`;
    case "task":
      return `${word(vocab, "ticket")}${ref === null ? "" : ` ${ref}`} closes`;
    case "moved-on":
      return `${session}'s next call passes or its turn ends`;
    case "declared":
      return `${session} records what it waits on`;
    case "declared-or-works":
      return `${session} records what it waits on or works again`;
    case "moves":
      return `${session} takes a turn again`;
    case "recovers":
      return `${session}'s agent runs again`;
    case "provider":
      return "the model provider recovers";
    default:
      return null;
  }
}

/** The line of a card nothing machine-checked ends, naming its owner when it has one: `clears only by hand (your call)`. */
export function byHandLabel(clears: ClearsJson): string {
  if (clears.ref === null) {
    return "clears only by hand";
  }
  return `clears only by hand (${clears.ref === "user" ? "your" : `${clears.ref}'s`} call)`;
}

/**
 * What the main session is asked about a `provider-incident` card: switch the stuck session to a model that works, told
 * the provider's own error. Null on any other card, and on one with no session to switch.
 */
export function providerIncidentRemedy(
  b: Pick<BlockerJson, "name" | "session" | "detail">,
): Remedy | null {
  if (b.name !== "provider-incident" || b.session === null) {
    return null;
  }
  const answer = b.detail === null ? "" : `: the provider answers "${b.detail}"`;
  return {
    message: `${b.session} is stuck on the model provider${answer}. Switch ${b.session} to a model that works so it can carry on.`,
    verb: `switch ${b.session}'s model`,
  };
}

/** The Blockers button's accessible name: "1 blocker", "3 blockers". */
export function blockersLabel(count: number): string {
  return `${count} ${count === 1 ? "blocker" : "blockers"}`;
}

/**
 * Clears one entry as the user by its number (`B12`): a card and a task link share one sequence. A refusal throws, as
 * every call of the client does.
 */
export async function clearBlocker(project: string, b: Pick<BlockerJson, "id">): Promise<void> {
  await postApiBlockersByIdClear({ path: { id: Number(b.id.slice(1)) }, query: { project } });
}

/** The Allow choices of a refused-call card, the split button's main one first. */
export const ALLOW_SCOPES: readonly { readonly scope: AllowScope; readonly label: string }[] = [
  { label: "Allow once", scope: "once" },
  { label: "Allow for 30 min", scope: "minutes" },
  { label: "Allow for this session", scope: "session" },
  { label: "Allow forever", scope: "forever" },
];

/**
 * Lets the refused session past the card's rule, as the user: `once` the refused call, `minutes` 30 minutes, `session`
 * until it ends, `forever` the rule's Settings switch off for every session. The session is told it may retry.
 */
export async function allowBlocker(
  project: string,
  b: Pick<BlockerJson, "id">,
  scope: AllowScope,
): Promise<void> {
  await postApiBlockersByIdAllow({
    body: { scope },
    path: { id: Number(b.id.slice(1)) },
    query: { project },
  });
}

/** Ends a pass past a guard rule early, as the user. */
export async function revokeGuardGrant(project: string, g: Pick<RuleGrant, "id">): Promise<void> {
  await postApiGuardGrantsByIdRevoke({ path: { id: g.id }, query: { project } });
}

/** What a pass says on its card: "Allowed once", "Allowed until 14:32", "Allowed for this session". */
export function grantLabel(g: Pick<RuleGrant, "scope" | "expires_ts">): string {
  switch (g.scope) {
    case "once":
      return "Allowed once";
    case "minutes": {
      const until = new Date((g.expires_ts ?? 0) * 1000);
      const hhmm = until.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      return `Allowed until ${hhmm}`;
    }
    default:
      return "Allowed for this session";
  }
}
