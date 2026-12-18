import type { ReactNode } from "react";

/** A status line: `count` in the ink, then its words; with no `count`, the card's empty state. */
export function StatLine({
  count,
  children,
}: {
  readonly count?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <p className="ov-stat">
      {count === undefined ? null : <span className="ov-stat-count">{count}</span>}
      {count === undefined ? null : " "}
      {children}
    </p>
  );
}

/** A second figure inside a `StatLine`, in the ink and not as large as its count. */
export function StatValue({ children }: { readonly children: ReactNode }) {
  return <span className="ov-stat-value">{children}</span>;
}
