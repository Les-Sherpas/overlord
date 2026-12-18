import type { BarPart } from "./SplitBar";

/** The legend under a `SplitBar`: a swatch, the count and the words of each part that has any. */
export function Legend({ parts }: { readonly parts: readonly BarPart[] }) {
  return (
    <ul className="ov-legend">
      {parts
        .filter((p) => p.count > 0)
        .map((p) => (
          <li className="ov-legend-item" key={p.label}>
            <span aria-hidden="true" className="ov-swatch" data-tone={p.tone} />
            <span className="ov-legend-count">{p.count}</span>
            {p.label}
          </li>
        ))}
    </ul>
  );
}
