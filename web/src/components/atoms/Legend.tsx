import { Button } from "@/components/atoms/Button";
import type { BarPart } from "./SplitBar";

/** The legend under a `SplitBar`: a swatch, the count and the words of each part that has any. */
export function Legend({ parts }: { readonly parts: readonly BarPart[] }) {
  return (
    <ul className="ov-legend">
      {parts
        .filter((p) => p.count > 0)
        .map((p) => (
          <li className="ov-legend-item" key={p.label}>
            {p.onSelect === undefined ? (
              <>
                <span aria-hidden="true" className="ov-swatch" data-tone={p.tone} />
                <span className="ov-legend-count">{p.count}</span>
                {p.label}
              </>
            ) : (
              <Button
                aria-pressed={p.selected === true}
                className="inline-flex cursor-pointer items-center gap-[inherit] rounded-sm underline-offset-2 hover:underline aria-pressed:text-foreground aria-pressed:underline"
                onClick={p.onSelect}
                variant="bare"
              >
                <span aria-hidden="true" className="ov-swatch" data-tone={p.tone} />
                <span className="ov-legend-count">{p.count}</span>
                {p.label}
              </Button>
            )}
          </li>
        ))}
    </ul>
  );
}
