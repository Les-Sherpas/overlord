import { type ReactNode, useId } from "react";
import { followInApp, type InAppLink } from "@/lib/links";

/**
 * The link in a row's primary cell. Its `::before` spans the whole cell (the cell is its positioned box), padding and a
 * phone's second line included, so a finger anywhere on the row's text block lands on the link. The row's other
 * controls stay out of its reach: the checkbox and actions have cells of their own, and a control on the second line
 * is drawn over the band.
 */
const PRIMARY =
  "block w-full min-w-0 rounded-md text-left outline-none focus-visible:ring-3 focus-visible:ring-ring/50 before:absolute before:inset-0 before:content-[''] [&>*]:relative";

/**
 * A row's action as a real link around its primary cell: a plain click follows it in the app, a modified one is the
 * browser's. Enter and Space both follow it. The cell's own text
 * names it; `hint` only describes it, so a screen reader still hears what the cell shows. The text sits over the
 * link's stretched band, so a pointer resting on it still reaches what it says on hover (a `title`).
 */
export function PrimaryControl({
  link,
  current,
  hint,
  children,
}: {
  readonly link: InAppLink;
  readonly current: boolean;
  readonly hint: string | null;
  readonly children: ReactNode;
}) {
  const hintId = useId();
  const describedBy = hint === null ? undefined : hintId;
  return (
    <>
      <a
        // i18n-ignore: an ARIA token
        aria-current={current ? "true" : undefined}
        aria-describedby={describedBy}
        className={PRIMARY}
        data-primary=""
        href={link.href}
        onClick={(event) => followInApp(event, link.follow)}
        onKeyDown={(event) => {
          if (event.key === " ") {
            event.preventDefault();
            link.follow();
          }
        }}
      >
        {children}
      </a>
      {hint === null ? null : (
        <span hidden={true} id={hintId}>
          {hint}
        </span>
      )}
    </>
  );
}
