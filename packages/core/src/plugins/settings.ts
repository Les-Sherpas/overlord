/**
 * The draft of a plugin setting in Settings (README section 7): the text a field holds for a declared setting, and the
 * value it writes. The server checks the same declaration again; this is the immediate reason a field shows.
 */
import type { SettingDecl } from "@overlord/api/client/types.gen";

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
