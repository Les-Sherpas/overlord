/**
 * The draft of a plugin setting in Settings (README section 7): the text a field holds for a declared setting, and the
 * value it writes. The server checks the same declaration again; this is the immediate reason a field shows.
 */
import type { SettingDecl, SettingSuggestion } from "@overlord/api/client/types.gen";
import { matchSorter, rankings } from "match-sorter";

export type SettingValue = string | number | boolean | null;

/** What a field shows for `value` of `decl`. */
export function draftOf(decl: SettingDecl, value: unknown): string {
  if (decl.type === "text" || decl.type === "choice") {
    return typeof value === "string" ? value : "";
  }
  return decl.type === "number" && typeof value === "number" ? String(value) : "";
}

export type Parsed =
  | { readonly ok: true; readonly value: SettingValue }
  | { readonly ok: false; readonly message: string };

/** The value `draft` writes for a text or number setting; an empty draft is null: the default. */
export function parseDraft(decl: SettingDecl, draft: string): Parsed {
  if (decl.type === "text") {
    if (draft === "") {
      return { ok: true, value: null };
    }
    if (decl.max != null && [...draft].length > decl.max) {
      return { message: `At most ${decl.max} characters.`, ok: false };
    }
    if (decl.pattern != null && !new RegExp(decl.pattern).test(draft)) {
      return { message: `Must match ${decl.pattern}.`, ok: false };
    }
    return { ok: true, value: draft };
  }
  if (decl.type === "number") {
    if (draft.trim() === "") {
      return { ok: true, value: null };
    }
    const value = Number(draft);
    if (!Number.isFinite(value) || value < decl.min || value > decl.max) {
      return { message: `A number from ${decl.min} to ${decl.max}.`, ok: false };
    }
    const steps = (value - decl.min) / decl.step;
    if (decl.step > 0 && Math.abs(steps - Math.round(steps)) > 1e-9) {
      return { message: `In steps of ${decl.step} from ${decl.min}.`, ok: false };
    }
    return { ok: true, value };
  }
  return { message: "Not a typed setting.", ok: false };
}

/**
 * The suggestions matching `query`, closest first: each word of it (a leading `#` dropped, so `#4` is the number 4)
 * must be in the label or the value, at its start, inside it or as the initials of its words, never as letters strewn
 * across it. The first word ranks; ties keep the given order. An empty query keeps every suggestion in order.
 */
export function rankSuggestions(
  suggestions: readonly SettingSuggestion[],
  query: string,
): readonly SettingSuggestion[] {
  return query
    .split(/\s+/u)
    .map((word) => word.replace(/^#/u, ""))
    .filter((word) => word !== "")
    .reduceRight<readonly SettingSuggestion[]>(
      (left, word) =>
        matchSorter(left, word, {
          baseSort: (a, b) => a.index - b.index,
          // Each part of an `owner/number` value on its own too, so `4` is the project number 4 before 14.
          keys: ["label", "value", (s) => s.value.split("/")],
          threshold: rankings.ACRONYM,
        }),
      suggestions,
    );
}

/** The suggestion `draft` names (its value in any case), when one does. */
export function suggestionOf(
  suggestions: readonly SettingSuggestion[],
  draft: string,
): SettingSuggestion | undefined {
  const named = draft.trim().toLowerCase();
  return suggestions.find((s) => s.value.toLowerCase() === named);
}
