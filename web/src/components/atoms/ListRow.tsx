import type { ReactNode } from "react";

/** A row of an `.ov-list`: an optional lead (a badge or tag), the title cut to one line, and facts at the end. */
export function ListRow({
  lead,
  meta,
  children,
}: {
  readonly lead?: ReactNode;
  readonly meta?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <li className="ov-row">
      {lead}
      <span className="ov-row-title">{children}</span>
      {meta === undefined ? null : <span className="ov-row-meta">{meta}</span>}
    </li>
  );
}
