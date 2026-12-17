import type { ServedRequest } from "@overlord/api/client/types.gen";

/** The provider Mimic names for its own account pool; any other one served the request as a fallback. */
// i18n-ignore: provider name
const POOL_PROVIDER = "Anthropic";

/**
 * Whose choice the composer's model chip shows: `chosen`, the session's own model (a concrete one); `auto`, a
 * `mimic/auto*` session, where Mimic picks the model and the effort; `fallback`, an auto session whose last request a
 * fallback provider served.
 */
export type ChipMode = "chosen" | "auto" | "fallback";

/** What served the session's last request, as the chip words it. */
export type Served = {
  /** The served model, `claude-` dropped (`opus-5-5`). */
  readonly model: string;
  /** The effort it was served at; null when the model takes none. */
  readonly effort: string | null;
  /** The fallback provider that answered; null when Mimic's pool did. */
  readonly provider: string | null;
};

export type ChipServed = {
  readonly mode: ChipMode;
  /** Null for a chosen model, and for an auto session before Mimic logged a request: the chip shows the selector. */
  readonly served: Served | null;
};

/** Whether `ref` (`provider/id`) is Mimic's auto router: `mimic/auto` or one of its variants (`mimic/auto-eco`). */
export function isAutoModel(ref: string | null): boolean {
  return ref === "mimic/auto" || (ref?.startsWith("mimic/auto-") ?? false);
}

/** What the chip of a session on model `ref` shows, given the request Mimic logged last for it. */
export function chipServed(ref: string | null, last: ServedRequest | null): ChipServed {
  if (!isAutoModel(ref)) {
    return { mode: "chosen", served: null };
  }
  if (last?.targetModel == null) {
    return { mode: "auto", served: null };
  }
  const provider = last.provider !== null && last.provider !== POOL_PROVIDER ? last.provider : null;
  return {
    mode: provider === null ? "auto" : "fallback",
    served: {
      effort: last.targetEffort,
      model: last.targetModel.replace(/^claude-/, ""),
      provider,
    },
  };
}
