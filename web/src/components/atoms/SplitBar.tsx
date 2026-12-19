/** The tones a bar part or a swatch takes: `kit.css`'s `data-tone` on `.ov-bar-part` and `.ov-swatch`. */
export type BarTone = "destructive" | "info" | "ok" | "primary" | "subtle" | "warn";

/** One part of a bar or legend: its count, its words and its tone. */
export type BarPart = {
  readonly count: number;
  readonly label: string;
  readonly tone: BarTone;
  /** A legend entry that does something when picked (the Tasks graph lights the tasks it counts): drawn as a button. */
  readonly onSelect?: () => void;
  /** The entry's effect is on now: `aria-pressed`. */
  readonly selected?: boolean;
};

/** A bar split into its parts' widths, each in its tone; drawn for the eye, the legend says the numbers. */
export function SplitBar({ parts }: { readonly parts: readonly BarPart[] }) {
  const total = parts.reduce((n, p) => n + p.count, 0);
  return (
    <div aria-hidden="true" className="ov-bar">
      {parts
        .filter((p) => p.count > 0)
        .map((p) => (
          <span
            className="ov-bar-part"
            data-tone={p.tone}
            key={p.label}
            style={{ flexGrow: p.count }}
          />
        ))}
      {total === 0 ? <span className="flex-1" /> : null}
    </div>
  );
}
