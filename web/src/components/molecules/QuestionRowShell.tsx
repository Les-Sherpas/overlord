import { cn } from "cn";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { followInApp, type InAppLink } from "@/lib/links";

/** A row's left bar: red for urgent or broken, amber for a question past a day or a card in the warn tone. */
export type RowBar = "danger" | "warn";

const BAR: Readonly<Record<RowBar, string>> = {
  danger: "bg-destructive-core",
  warn: "bg-warn-core",
};

/**
 * The question in prose, cut at three lines; Show all, under a cut one, unfolds it. `relative` keeps the toggle over a
 * linked row's stretched band.
 */
function RowSummary({ text }: { readonly text: string }) {
  const para = useRef<HTMLParagraphElement>(null);
  const [full, setFull] = useState(false);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const p = para.current;
    if (p === null || full) {
      return;
    }
    const measure = () => setCut(p.scrollHeight > p.clientHeight);
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(p);
    return () => seen.disconnect();
  }, [full]);
  return (
    <div className="flex flex-col items-start">
      <p
        className={cn("text-pretty text-sm break-words", !full && "line-clamp-3")}
        ref={para}
        title={full ? undefined : text}
      >
        {text}
      </p>
      {cut ? (
        <Button
          aria-expanded={full}
          className="relative px-0"
          onClick={() => setFull(!full)}
          size="xs"
          variant="link"
        >
          {full ? "Show less" : "Show all"}
        </Button>
      ) : null}
    </div>
  );
}

/**
 * One row: who asks and since when, the question in prose, then the row's answers and Cite. With `link`, the asker is
 * a link whose `::before` spans the row, so a click anywhere on it follows the link; the row's controls are
 * `relative`, drawn over that band.
 */
export function QuestionRowShell({
  asker,
  link,
  age,
  summary,
  detail,
  body,
  failure,
  bar,
  chip,
  note,
  pointed = false,
  children,
}: {
  readonly asker: string;
  /** Where the whole row leads; `title` describes it. None: the row is not a link. */
  readonly link?: (InAppLink & { readonly title: string }) | undefined;
  readonly age: ReactNode;
  /** The question in prose; none when `body` is a card, which carries its own title. */
  readonly summary?: string | undefined;
  /** The colour of the bar down the row's left edge; none draws none. */
  readonly bar?: RowBar | undefined;
  /** A chip before the asker's name. */
  readonly chip?: ReactNode;
  /** A line under the summary, in prose. */
  readonly note?: ReactNode;
  /** The exact call an approval asks to run, in mono under the question. */
  readonly detail?: string;
  /** A card's own body, drawn between the question and its answers. */
  readonly body?: ReactNode;
  readonly failure?: string | null | undefined;
  /** The list was opened at this row: it scrolls into view. */
  readonly pointed?: boolean;
  readonly children?: ReactNode;
}) {
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (pointed) {
      row.current?.scrollIntoView?.({ block: "nearest" });
    }
  }, [pointed]);
  return (
    <li
      data-pointed={pointed ? "" : undefined}
      ref={row}
      className={cn(
        "relative flex shrink-0 flex-col gap-1.5 border-b border-border-faint px-3 py-2.5 last:border-b-0 pointer-coarse:py-3",
        link !== undefined &&
          "cursor-pointer hover:bg-muted/70 has-[[data-row-link]:focus-visible]:bg-muted/70",
      )}
      data-bar={bar}
    >
      {bar === undefined ? null : (
        <span aria-hidden="true" className={`absolute inset-y-0 left-0 w-1 ${BAR[bar]}`} />
      )}
      <div className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
        <span className="flex min-w-0 items-center gap-1.5">
          {chip}
          {link === undefined ? (
            <span className="min-w-0 truncate font-medium text-foreground">{asker}</span>
          ) : (
            <a
              className="min-w-0 truncate font-medium text-foreground outline-none before:absolute before:inset-0 before:content-[''] focus-visible:underline"
              data-row-link=""
              href={link.href}
              onClick={(event) => followInApp(event, link.follow)}
              title={link.title}
            >
              {asker}
            </a>
          )}
        </span>
        {age}
      </div>
      {summary === undefined ? null : <RowSummary text={summary} />}
      {note === undefined ? null : (
        <div className="relative text-pretty text-xs text-muted-foreground">{note}</div>
      )}
      {detail === undefined ? null : (
        <code className="relative block max-h-24 overflow-y-auto rounded-sm bg-muted px-2 py-1 font-mono text-muted-foreground text-xs break-all whitespace-pre-wrap">
          {detail}
        </code>
      )}
      {body}
      {children === undefined ? null : (
        <div className="relative flex flex-wrap items-center gap-1.5">{children}</div>
      )}
      {failure == null ? null : (
        <ErrorLine className="text-pretty" size="xs">
          {failure}
        </ErrorLine>
      )}
    </li>
  );
}
