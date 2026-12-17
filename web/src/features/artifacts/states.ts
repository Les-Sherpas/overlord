import type { ArtifactState } from "@overlord/api/artifacts/api";
import { isClientError, messageOf } from "@overlord/api/errors";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "@overlord/core/vocab";
import { artifactsText } from "./artifacts.i18n";

/** The badge an artifact's state draws as, in the dock and in its own window. */
export const STATE_BADGE = {
  archived: "outline",
  ended: "secondary",
  open: "ok",
} as const satisfies Record<ArtifactState, "ok" | "secondary" | "outline">;

/** What a closed artifact's banner says: it still opens, read-only. */
export function closedWords(state: Exclude<ArtifactState, "open">, vocab: Vocab): string {
  return state === "archived"
    ? artifactsText("archived", { ticket: word(vocab, "ticket") })
    : artifactsText("ended");
}

const STATE_WORD = {
  archived: "stateArchived",
  ended: "stateEnded",
  open: "stateOpen",
} as const satisfies Record<ArtifactState, string>;

/** An artifact's state as its badge says it. */
export function artifactStateWord(state: ArtifactState): string {
  return artifactsText(STATE_WORD[state]);
}

/** What a viewer says when the artifact can't be shown, and whether asking again could help. */
export type Failure = {
  readonly words: string;
  readonly detail: string | null;
  readonly retry: boolean;
};

export function failureOf(error: unknown): Failure {
  const detail = messageOf(error);
  return isClientError(error)
    ? { detail, retry: false, words: artifactsText("gone") }
    : { detail, retry: true, words: artifactsText("viewerDown") };
}

/** The page that shows artifact `id` of workspace `project` alone, without Overlord's shell. */
export function aloneHref(project: string, id: string): string {
  return `/artifact/${encodeURIComponent(id)}?${new URLSearchParams({ project })}`;
}

/**
 * Opens artifact `id` alone in a window of its own, named after it: asked again, the same window comes back rather than
 * another, and the page it holds draws no shell, so no second Overlord opens.
 */
export function openAlone(project: string, id: string): void {
  window.open(aloneHref(project, id), `overlord-artifact-${id}`, "popup,width=1100,height=820");
}
