import type { Delivery } from "@overlord/core/chat/delivery";
import { DELIVERY_ICONS } from "./ActionButton";

/** The sigil before the box: the shell's `❯`, or the checked destination's glyph while a turn runs. */
export function PromptSigil({ route }: { readonly route: Delivery | null }) {
  const Icon = route === null ? null : DELIVERY_ICONS[route];
  return (
    <span aria-hidden="true" className="shrink-0 pt-0.5 text-primary">
      {Icon === null ? (
        // The shell's prompt, in the mono: the box is where the owner types.
        <span className="font-mono text-base leading-none font-semibold">❯</span>
      ) : (
        <Icon className="size-3.75" />
      )}
    </span>
  );
}
