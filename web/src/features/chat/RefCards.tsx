import { type Catalog, type RefRange, SPACER } from "@overlord/core/chat/chips";
import { cn } from "cn";
import type { RefObject } from "react";
import { chipLook } from "./Chip";
import { CHIP_INK, chipTone } from "./chipTone";
import { COMPOSER_TEXT } from "./text";

/**
 * The composer's chips drawn: a layer behind the textarea holding its very text, transparent, in its own box, so
 * each chip's label sits on its chip exactly where the textarea draws it, wrapping as it wraps, the chip's icon over
 * the label's leading spacer. The textarea stays the editor (IME, phone keyboards, undo); this only paints. Its box
 * must match the textarea's: same padding, size and wrapping. `marks` gets each chip's element, in `refs`' order, for
 * the composer to find the one under the pointer.
 */
export function RefCards({
  catalog,
  marks,
  mirror,
  refs,
  text,
}: {
  readonly catalog: Catalog | null;
  readonly marks: RefObject<(HTMLElement | null)[]>;
  readonly mirror: RefObject<HTMLDivElement | null>;
  readonly refs: readonly RefRange[];
  readonly text: string;
}) {
  const parts: React.ReactNode[] = [];
  let at = 0;
  refs.forEach((r, index) => {
    const look = chipLook(r.chip, catalog);
    const Icon = look.icon;
    parts.push(text.slice(at, r.start));
    parts.push(
      <mark
        className={cn(
          "relative rounded-sm text-transparent [box-decoration-break:clone]",
          chipTone({ frame: "halo", tone: look.tone }),
        )}
        data-chip={r.chip.kind}
        key={r.start}
        ref={(el) => {
          marks.current[index] = el;
        }}
      >
        {/* The icon over the spacer alone: a label that wraps keeps it on its first line. */}
        <span className="relative">
          {SPACER}
          <Icon
            aria-hidden="true"
            className={cn("absolute top-1/2 left-0 size-3 -translate-y-1/2", CHIP_INK[look.tone])}
          />
        </span>
        {text.slice(r.start + SPACER.length, r.end)}
      </mark>,
    );
    at = r.end;
  });
  parts.push(text.slice(at));
  return (
    <div
      aria-hidden="true"
      className={cn(
        "pointer-events-none absolute inset-0 overflow-hidden [overflow-wrap:anywhere] whitespace-pre-wrap text-transparent",
        COMPOSER_TEXT,
      )}
      data-testid="ref-cards"
      ref={mirror}
    >
      {parts}
      {/* A trailing newline takes a line in the textarea; a space gives the mirror the same last line. */}{" "}
    </div>
  );
}
