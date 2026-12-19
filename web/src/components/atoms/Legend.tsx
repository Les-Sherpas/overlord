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
              <button
                aria-pressed={p.selected === true}
                className="inline-flex cursor-pointer items-center gap-[inherit] rounded-sm underline-offset-2 hover:underline focus-visible:outline-2 focus-visible:outline-ring aria-pressed:text-foreground aria-pressed:underline"
                onClick={p.onSelect}
                type="button"
              >
                <span aria-hidden="true" className="ov-swatch" data-tone={p.tone} />
                <span className="ov-legend-count">{p.count}</span>
                {p.label}
              </button>
            )}
          </li>
        ))}
    </ul>
  );
}
