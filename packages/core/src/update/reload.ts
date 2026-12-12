/**
 * Whether a page drawn by one build reloads onto the build overlordd serves now. Pure: the web app gathers the facts
 * (its service worker's version, the upgrade status, the page's state) and acts on the answer (`web/src/pwa.ts`).
 *
 * An upgrade a person asked for (`overlord upgrade`, Upgrade now) reloads at once, the drafts carried over the reload
 * first. An automatic one reloads as soon as nothing on the page would be lost: right away on a hidden or idle page,
 * else once the owner stops typing, closes the dialog and sends or drops what no store keeps.
 */

/** `stay`: nothing to do, or nothing more to try; `reload` now; `defer`: ask again when the page settles. */
export type ReloadDecision = "stay" | "reload" | "defer";

export type ReloadFacts = {
  /** The build the page runs, from its `index.html`. */
  readonly pageBuild: string;
  /** The build overlordd serves, as the service worker that took over says. */
  readonly servedBuild: string;
  /** The build this tab's last update reload aimed at; null when it made none. */
  readonly reloadedFor: string | null;
  /** A person asked for the upgrade that shipped the served build (`upgradedByHandSince`). */
  readonly byHand: boolean;
  /** The page holds something a reload would lose (`pageBusy`). */
  readonly busy: boolean;
};

/**
 * What to do about `servedBuild`. A tab that already reloaded for this build and still runs another stays, so a
 * reload that landed on a stale page never loops: the update notice offers the reload instead.
 */
export function reloadDecision(facts: ReloadFacts): ReloadDecision {
  if (facts.servedBuild === facts.pageBuild || facts.reloadedFor === facts.servedBuild) {
    return "stay";
  }
  return facts.byHand || !facts.busy ? "reload" : "defer";
}

/**
 * Whether the newest upgrade was a person's request made since the page loaded: `requestedByHandTs` is the upgrade
 * status's `requested_by_hand_ts` (seconds), `pageLoadedMs` the page's start (milliseconds). An older request shipped
 * the build this page was drawn by, not the one it is offered.
 */
export function upgradedByHandSince(
  requestedByHandTs: number | null,
  pageLoadedMs: number,
): boolean {
  return requestedByHandTs !== null && requestedByHandTs * 1000 >= pageLoadedMs;
}

export type PageState = {
  readonly hidden: boolean;
  /** Focus is in a text field, a select or an editable region. */
  readonly typing: boolean;
  /** A dialog or a popup form is open. */
  readonly dialogOpen: boolean;
  /** A composer draft holds images or excerpts, or an ask form holds answers: what no store keeps across a reload. */
  readonly unkeptDraft: boolean;
};

/**
 * Whether reloading now would lose something. A composer's text is stored as it is typed, so typing counts only on a
 * page in view, where reloading would yank the field from under the owner; an open form and an unkept draft count
 * hidden or not.
 */
export function pageBusy(state: PageState): boolean {
  return state.unkeptDraft || state.dialogOpen || (!state.hidden && state.typing);
}
