import { useRowOpen } from "@overlord/core/chat/openRows";
import { cn } from "cn";
import { ChevronRightIcon } from "lucide-react";
import { type ReactNode, useEffect, useId, useLayoutEffect, useRef } from "react";
import { Button } from "@/components/atoms/Button";
import { Tip } from "@/components/atoms/Tooltip";

/** An opened row's prose (a message's words, a thought): the chat's label size, its line breaks kept. */
export const EVENT_PROSE =
  "whitespace-pre-wrap text-(length:--chat-label) [overflow-wrap:anywhere]";

type Props = {
  /** The kind's glyph, drawn 14px in the row's 16px icon column. */
  readonly icon: ReactNode;
  /** Who or what: `Worked for 54s`, `FlimsyCarson → me:`, `Thinking`. Never cut. */
  readonly lead?: ReactNode | undefined;
  /** What it said or did, cut with an ellipsis to the row. */
  readonly detail?: ReactNode | undefined;
  /** The detail in mono: a command, a path. */
  readonly mono?: boolean;
  /** Counts and states after the detail: `1 failed`, `running`; its tone is its own. */
  readonly status?: ReactNode | undefined;
  /** Buttons at the row's end, before the time. */
  readonly actions?: ReactNode | undefined;
  /** When, in the time column at the row's end. */
  readonly time?: ReactNode | undefined;
  /** A failure: the icon in the danger tone. */
  readonly tone?: "destructive" | undefined;
  readonly title?: string | undefined;
  readonly className?: string | undefined;
  /** What the row opens to; without one the row is a plain line. */
  readonly body?: ReactNode | undefined;
  /** The row's key in the transcript's open rows, so its state outlives a redraw. */
  readonly openKey?: string | undefined;
  /** Open until the user closes it, whatever the Details switch says: a failed call. */
  readonly defaultOpen?: boolean;
  /** The body holds the detail in full: an opened row drops it from its line. */
  readonly detailInBody?: boolean;
  /** The detail is all there is to open: the line toggles it between one cut line and its words in full, with no body. */
  readonly wraps?: boolean;
  /**
   * Keep a closed body in the page, hidden until the browser's find reaches it, which opens it. Off, a closed body is not
   * drawn at all: a run of calls holds thousands of lines the user rarely opens.
   */
  readonly findable?: boolean;
};

/**
 * One line of what happens behind the conversation: a run of work, a message between agents, a notice, a queued
 * message. Icon, lead, detail, status, chevron, then the time, in the same columns on every row; with a `body`, the
 * whole line is the toggle that opens it under a rail.
 */
export function EventLine({
  icon,
  lead,
  detail,
  mono = false,
  status,
  actions,
  time,
  tone,
  title,
  className,
  body,
  openKey,
  defaultOpen = false,
  detailInBody = false,
  wraps = false,
  findable = false,
}: Props) {
  const id = useId();
  const [open, setOpen] = useRowOpen(openKey ?? id, defaultOpen);
  const opens = body !== undefined || wraps;
  const drawn = body !== undefined && (open || findable);
  const wrapped = wraps && open;
  const panel = useRef<HTMLDivElement>(null);
  const clicked = useRef(false);
  // React draws `hidden` as a boolean only: `until-found` is set here, so a find in the page still reaches the body.
  useLayoutEffect(() => {
    if (findable) {
      if (open) {
        panel.current?.removeAttribute("hidden");
      } else {
        panel.current?.setAttribute("hidden", "until-found");
      }
    }
  }, [findable, open]);
  useEffect(() => {
    const node = panel.current;
    if (!findable || node === null) {
      return;
    }
    const found = () => setOpen(true);
    node.addEventListener("beforematch", found);
    return () => node.removeEventListener("beforematch", found);
  }, [findable, setOpen]);

  const line = (
    <>
      <span
        aria-hidden="true"
        className={cn(
          "flex size-4 shrink-0 items-center justify-center [&_svg]:size-3.5",
          wrapped && "mt-1",
          tone === "destructive" && "text-destructive",
        )}
      >
        {icon}
      </span>
      {/* The spaces between the parts are for the line's accessible name; a flex row draws none. */}
      {lead === undefined ? null : (
        <>
          <span className="shrink-0 font-medium">{lead}</span>{" "}
        </>
      )}
      <span
        className={cn(
          "min-w-0 flex-1",
          wrapped ? "py-0.5 whitespace-pre-wrap [overflow-wrap:anywhere]" : "truncate",
          mono && "font-mono",
        )}
      >
        {open && detailInBody ? null : detail}
      </span>
      {status === undefined ? null : (
        <>
          {" "}
          <span className="flex shrink-0 items-center gap-1 [&_svg]:size-3.5">{status}</span>
        </>
      )}
      {opens ? (
        <ChevronRightIcon
          aria-hidden="true"
          className="size-3.5 shrink-0 transition-transform group-aria-expanded/event:rotate-90"
        />
      ) : null}
    </>
  );

  return (
    <div
      className={cn(
        "min-w-0 text-(length:--chat-meta) text-muted-foreground tabular-nums",
        className,
      )}
    >
      <div
        className={cn(
          "flex min-h-6 min-w-0 gap-1.5 pointer-coarse:min-h-11",
          wrapped ? "items-start" : "items-center",
        )}
      >
        {opens ? (
          <Tip text={title}>
            <Button
              aria-controls={drawn ? `${id}-body` : undefined}
              aria-expanded={open}
              className={cn(
                "group/event flex min-w-0 flex-1 cursor-pointer gap-1.5 self-stretch rounded-sm text-left hover:text-foreground",
                wrapped ? "items-start" : "items-center",
              )}
              onClick={() => {
                clicked.current = true;
                setOpen(!open);
              }}
              variant="bare"
            >
              {line}
            </Button>
          </Tip>
        ) : (
          <Tip text={title}>
            <div className="flex min-w-0 flex-1 items-center gap-1.5">{line}</div>
          </Tip>
        )}
        {actions}
        {time === undefined ? null : (
          <span
            className={cn(
              "min-w-[4.6em] shrink-0 text-right",
              // A phone's log keeps the line's room for its words: a closed row shows the time alone, its date heard
              // and back once the row is opened. A row that cannot open keeps its date in view.
              opens && !open && "@max-[37rem]:[&_[data-day]]:sr-only",
              wrapped && "mt-0.5",
            )}
          >
            {time}
          </span>
        )}
      </div>
      {drawn ? (
        // The rail and its spacing sit inside: a closed `until-found` panel keeps its own box, so it must have none.
        <div id={`${id}-body`} ref={panel}>
          <div
            className={cn(
              "mt-0.5 mb-1 ml-[calc(--spacing(2)-0.5px)] min-w-0 border-l pl-3",
              open &&
                clicked.current &&
                "motion-safe:animate-in motion-safe:fade-in-0 motion-safe:slide-in-from-top-1",
            )}
          >
            {body}
          </div>
        </div>
      ) : null}
    </div>
  );
}
