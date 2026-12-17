/**
 * Shared parts as Settings → Roles says and changes them, with no state and no drawing: which parts a role can fork or
 * stop reading, where a shared part lands in a stack, the stack a write sends, who reads what (the Used by overview),
 * and what a part's page says of it.
 */
import type {
  IncludeV1,
  PartSummaryV1,
  PositionV1,
  Profile,
  RoleV1,
  StackIncludeBodyV1,
} from "@overlord/api/client/types.gen";
import { sharedPartsText } from "./sharedParts.i18n";

/** The common prompt, every role's first part: never forked, never left out of a stack (overlordd's `COMMON`). */
export const COMMON_PART = "common";

/** Whether Overlord writes every rule of `part` (the peers part): read-only, its text no setting edits. */
export function isGeneratedPart(part: Pick<PartSummaryV1, "kind" | "counts">): boolean {
  return (
    part.kind === "ruled" && part.counts.total > 0 && part.counts.generated === part.counts.total
  );
}

/**
 * Whether a role can do without shared part `part`: take a copy of its own (fork) or stop reading it. Never the common
 * prompt, which carries the session's identity, nor Overlord's peers text, which a stack reading it keeps (overlordd
 * refuses a stack that drops it).
 */
export function isOptionalShared(
  part: Pick<PartSummaryV1, "id" | "scope" | "kind" | "counts">,
): boolean {
  return part.scope === "shared" && part.id !== COMMON_PART && !isGeneratedPart(part);
}

/** Where a role reads a shared part it starts reading: right before its own parts, or after them, last. */
export type SharedPlace = "beforeOwn" | "last";

/**
 * The 1-based position a shared part takes in `stack` at `place`: before the role's first own part (the shared parts
 * come first, and a role's own parts stay together), or last; never before the common prompt.
 */
export function sharedPosition(stack: readonly IncludeV1[], place: SharedPlace): number {
  const own = stack.findIndex((i) => i.state === "present" && i.scope === "local");
  const at = place === "last" || own === -1 ? stack.length + 1 : own + 1;
  return Math.max(2, at);
}

/**
 * Where each of `picked` reads a new shared part at `place`, in `roles`' order: the positions a promotion or a new
 * part sends, from stacks read right before (`freshRoles`), never the cache, where a stack changed since would
 * misplace the part.
 */
export function sharedPositions(
  roles: readonly Pick<RoleV1, "role" | "stack">[],
  picked: readonly Profile[],
  place: SharedPlace,
): PositionV1[] {
  return roles
    .filter((r) => picked.includes(r.role))
    .map((r) => ({ position: sharedPosition(r.stack, place), role: r.role }));
}

/** `stack` as a stack write takes it: each part with the rules this role switches off of it. */
export function stackBody(
  stack: readonly Pick<IncludeV1, "part" | "disabledRules">[],
): StackIncludeBodyV1[] {
  return stack.map((i) => ({ disabledRules: [...i.disabledRules], part: i.part }));
}

/** `stack` reading `part` too, at 1-based `position`. */
export function withInclude(
  stack: readonly Pick<IncludeV1, "part" | "disabledRules">[],
  part: string,
  position: number,
): StackIncludeBodyV1[] {
  const body = stackBody(stack);
  body.splice(position - 1, 0, { disabledRules: [], part });
  return body;
}

/** `stack` no longer reading `part`. */
export function withoutInclude(
  stack: readonly Pick<IncludeV1, "part" | "disabledRules">[],
  part: string,
): StackIncludeBodyV1[] {
  return stackBody(stack.filter((i) => i.part !== part));
}

/** One row of the Used by overview: a part, and its place in each role's stack (null where the role does not read it). */
export type UsedByRow = {
  readonly part: PartSummaryV1;
  readonly places: readonly (number | null)[];
};

/** Every part by the roles `roles`, in that column order: where each reads it. The shared parts first, then each role's own. */
export function usedByMatrix(
  parts: readonly PartSummaryV1[],
  roles: readonly Profile[],
): readonly UsedByRow[] {
  const row = (part: PartSummaryV1): UsedByRow => ({
    part,
    places: roles.map((r) => part.usedBy.find((u) => u.role === r)?.position ?? null),
  });
  return [
    ...parts.filter((p) => p.scope === "shared").map(row),
    ...parts.filter((p) => p.scope === "local").map(row),
  ];
}

/** Where a role's own part was copied from: `forked from Merge procedure at revision 3 · it changed since`; "" for none. */
export function forkedText(
  part: Pick<PartSummaryV1, "forkedFrom">,
  titleOf: (id: string) => string,
): string {
  const from = part.forkedFrom;
  if (from === null) {
    return "";
  }
  const at = sharedPartsText("forkedFrom", { part: titleOf(from.part), revision: from.revision });
  return from.sourceMoved ? sharedPartsText("changedSince", { forked: at }) : at;
}

/** Who wrote a shared part and its revision, beside its `shared` badge on its page: `shipped · revision 4`. */
export function partFacts(part: Pick<PartSummaryV1, "owner" | "revision" | "edited">): string {
  const by = sharedPartsText(
    part.owner === "repo" ? (part.edited ? "shippedEdited" : "shipped") : "madeHere",
  );
  return sharedPartsText("facts", { by, revision: part.revision });
}

/**
 * Why a new part's id cannot be saved yet: none given, or one a part already has. Its form (lowercase words joined by
 * dashes) is overlordd's check, said by its refusal.
 */
export function partIdProblem(id: string, taken: readonly string[]): string | null {
  const t = id.trim();
  if (t === "") {
    return sharedPartsText("idMissing");
  }
  return taken.includes(t) ? sharedPartsText("idTaken", { id: t }) : null;
}
