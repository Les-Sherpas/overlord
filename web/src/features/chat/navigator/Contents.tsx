import { KIND_LABELS, type NavKind, type NavLine } from "@overlord/core/chat/navigator/entries";
import { titleId } from "@overlord/core/chat/navigator/useTitles";
import { cn } from "cn";
import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/atoms/Button";
import { Tip, Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { KIND_STYLE, KindIcon } from "./kinds";

/** One line's height, in pixels: every line is one line of text, so the list can draw only what shows. */
export const LINE = 28;
/** Lines past which only those in view (and a margin) are drawn. */
export const WINDOW_FROM = 200;
/** Lines drawn past each edge of the view when windowed. */
const MARGIN = 12;

/** The line a key event came from, by its `data-line`; NaN for anything else. */
function lineOf(target: EventTarget): number {
  return target instanceof HTMLElement ? Number(target.dataset.line ?? Number.NaN) : Number.NaN;
}

/** The line a key moves to from line `at` of `count`; undefined for a key the list does not take. */
function keyTarget(key: string, at: number, count: number): number | undefined {
  const to = { ArrowDown: at + 1, ArrowUp: at - 1, End: count - 1, Home: 0 }[key];
  return to === undefined ? undefined : Math.min(count - 1, Math.max(0, to));
}

/** Scrolls `list` the least that brings line `at` into view. */
function scrollToLine(list: HTMLElement, at: number): void {
  const top = at * LINE;
  if (top < list.scrollTop) {
    list.scrollTop = top;
  } else if (top + LINE > list.scrollTop + list.clientHeight) {
    list.scrollTop = top + LINE - list.clientHeight;
  }
}

/** A section's lines, its first and last, by index in the list. */
type SectionSpan = { first: number; last: number };

/** Each section's lines, first and last, by section index. */
function spansOf(lines: readonly NavLine[]): SectionSpan[] {
  const spans: SectionSpan[] = [];
  lines.forEach((line, at) => {
    if (line.level === 0) {
      spans[line.section] = { first: at, last: at };
    } else {
      const span = spans[line.section];
      if (span !== undefined) {
        span.last = at;
      }
    }
  });
  return spans;
}

/** A section's node and a moment's, in pixels: the spine runs between them. */
const SECTION_NODE = 24;
const MOMENT_NODE = 20;

/** A line's title: the model's once kept, else the heuristic one. */
export function lineTitle(line: NavLine, titles: ReadonlyMap<string, string>): string {
  return (line.ref === null ? undefined : titles.get(titleId(line.ref))) ?? line.title;
}

/** A section's line in its kind's icon and colour: a filled node, a moment's a ring hung from it. */
function LineNode({ kind, section }: { readonly kind: NavKind; readonly section: boolean }) {
  return section ? (
    <span
      className={cn(
        "flex size-6 shrink-0 items-center justify-center rounded-full bg-current/15",
        KIND_STYLE[kind].text,
      )}
    >
      <KindIcon kind={kind} />
    </span>
  ) : (
    <span
      className={cn(
        "ml-0.5 flex size-5 shrink-0 items-center justify-center rounded-full border border-current/45",
        KIND_STYLE[kind].text,
      )}
    >
      <KindIcon className="size-3" kind={kind} />
    </span>
  );
}

/**
 * Under the lines, for the sections with a line drawn (`first` to `last`, exclusive): the reader's section tinted whole,
 * and each section's spine from its node down through its moments'.
 */
function SectionSpans({
  current,
  first,
  last,
  lines,
  spans,
}: {
  readonly current: number;
  readonly first: number;
  readonly last: number;
  readonly lines: readonly NavLine[];
  readonly spans: readonly SectionSpan[];
}) {
  const drawn: ReactNode[] = [];
  for (let at = first; at < last; ) {
    const section = lines[at]?.section;
    const span = section === undefined ? undefined : spans[section];
    if (span === undefined) {
      at += 1;
      continue;
    }
    at = span.last + 1;
    const here = section === current;
    // Include the joins into and out of the window, but not the rest of a long section's spine.
    const start = Math.max(span.first, first - 1);
    const end = Math.min(span.last, last);
    if (!here && start >= end) {
      continue;
    }
    drawn.push(
      <div key={`span:${lines[span.first]?.key}`}>
        {here ? (
          <span
            className="absolute inset-x-0 rounded-lg bg-accent"
            data-span="current"
            style={{ height: (span.last - span.first + 1) * LINE, top: span.first * LINE }}
          />
        ) : null}
        {start < end ? (
          <span data-span="spine">
            {Array.from({ length: end - start }, (_, i) => {
              const line = start + i;
              // From under one node to the top of the next, so the spine never shows through a ring.
              const from =
                line * LINE + (LINE + (line === span.first ? SECTION_NODE : MOMENT_NODE)) / 2;
              const to = (line + 1) * LINE + (LINE - MOMENT_NODE) / 2;
              return (
                <span
                  className="absolute left-6 w-px -translate-x-1/2 bg-border-strong"
                  key={lines[line + 1]?.key}
                  style={{ height: to - from, top: from }}
                />
              );
            })}
          </span>
        ) : null}
      </div>,
    );
  }
  return (
    <div aria-hidden="true" className="relative h-0">
      {drawn}
    </div>
  );
}

/**
 * The conversation's contents: a line per message of the user's (a section), the moments that matter under it, each a node
 * in its kind's icon and colour on one axis, a section's moments hung from it by a spine. The section the reader is in
 * is tinted whole and kept in view; a line jumps to its row. The arrow keys move between lines, Home and End to the
 * ends. Past `WINDOW_FROM` lines only those in view are drawn.
 */
export function Contents({
  lines,
  titles,
  current,
  jump,
  compact = false,
  className,
}: {
  readonly lines: readonly NavLine[];
  readonly titles: ReadonlyMap<string, string>;
  /** The section the reader is in, its index. */
  readonly current: number;
  readonly jump: (key: string) => void;
  /** Only each line's node, in a column as narrow as the minimap: its title stays the line's name and tooltip. */
  readonly compact?: boolean;
  readonly className?: string;
}) {
  const list = useRef<HTMLDivElement>(null);
  const [scroll, setScroll] = useState({ top: 0, height: 0 });
  const [focus, setFocus] = useState<number | null>(null);
  const windowed = lines.length > WINDOW_FROM;
  const spans = useMemo(() => spansOf(lines), [lines]);
  const currentLine = spans[current]?.first ?? -1;

  // The current section stays in view, unless the reader moves through the list themself.
  useLayoutEffect(() => {
    const el = list.current;
    if (el === null || currentLine < 0 || focus !== null) {
      return;
    }
    const top = currentLine * LINE;
    if (top < el.scrollTop || top + LINE > el.scrollTop + el.clientHeight) {
      el.scrollTop = Math.max(0, top - el.clientHeight / 3);
    }
  }, [currentLine, focus]);

  // The window follows the list's height as well as its scroll: a pane that grows draws the lines it now shows. jsdom
  // has no ResizeObserver: there the first measure stands.
  useLayoutEffect(() => {
    const el = list.current;
    if (el === null) {
      return;
    }
    const measure = () => setScroll({ height: el.clientHeight, top: el.scrollTop });
    measure();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const sizes = new ResizeObserver(measure);
    sizes.observe(el);
    return () => sizes.disconnect();
  }, []);

  // A line the keys moved to is focused once drawn.
  useEffect(() => {
    if (focus !== null) {
      list.current?.querySelector<HTMLElement>(`[data-line="${focus}"]`)?.focus();
    }
  }, [focus]);

  const first = windowed ? Math.max(0, Math.floor(scroll.top / LINE) - MARGIN) : 0;
  const last = windowed
    ? Math.min(lines.length, Math.ceil((scroll.top + scroll.height) / LINE) + MARGIN)
    : lines.length;
  // The one line in the Tab order: the one the keys moved to, else the reader's section, else the first. It is drawn
  // even out of the window, so Tab always lands in the list and a focused line never unmounts under its focus.
  const stop = focus ?? Math.max(0, currentLine);
  const drawn =
    stop < first || stop >= last
      ? [stop, ...Array.from({ length: last - first }, (_, i) => first + i)]
      : Array.from({ length: last - first }, (_, i) => first + i);

  const move = (event: KeyboardEvent) => {
    const at = lineOf(event.target);
    const next = Number.isNaN(at) ? undefined : keyTarget(event.key, at, lines.length);
    if (next === undefined) {
      return;
    }
    event.preventDefault();
    const el = list.current;
    if (el !== null) {
      scrollToLine(el, next);
      // The window follows now, not on the scroll event: the line must be drawn when the focus moves to it.
      setScroll({ height: el.clientHeight, top: el.scrollTop });
    }
    setFocus(next);
  };

  return (
    <div
      className={cn("min-h-0 overflow-y-auto overscroll-contain scrollbar-thin", className)}
      onScroll={(event) => {
        const el = event.currentTarget;
        setScroll({ height: el.clientHeight, top: el.scrollTop });
      }}
      ref={list}
    >
      {/* The reader's section and each section's spine, drawn under its lines for the sections in the window. */}
      <SectionSpans current={current} first={first} last={last} lines={lines} spans={spans} />
      <ul
        className="relative"
        onBlur={(event) => {
          if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
            setFocus(null);
          }
        }}
        onKeyDown={move}
        style={{ height: lines.length * LINE }}
      >
        {drawn.map((at) => {
          const line = lines[at];
          if (line === undefined) {
            return null;
          }
          const section = line.level === 0;
          const here = section && line.section === current;
          const title = lineTitle(line, titles);
          const node = <LineNode kind={line.kind} section={section} />;
          const lineButton = (children?: ReactNode) => (
            <Button
              aria-current={here ? "location" : undefined}
              aria-label={`${KIND_LABELS[line.kind]}: ${title}`}
              className={cn(
                "h-full gap-2 rounded-lg pr-2 pl-3 text-xs transition-colors hover:bg-foreground/5",
                section ? "font-medium text-foreground" : "text-muted-foreground",
              )}
              data-line={at}
              data-node={section ? "section" : "moment"}
              onClick={() => jump(line.key)}
              tabIndex={at === stop ? 0 : -1}
              variant="row"
            >
              {children}
            </Button>
          );
          return (
            <li
              className="absolute inset-x-0"
              key={`${line.key}:${line.level}`}
              style={{ height: LINE, top: at * LINE }}
            >
              {compact ? (
                // The icon alone: its kind and title show at once beside it, on hover and on the keyboard's focus.
                <Tooltip>
                  <TooltipTrigger delay={0} render={lineButton(node)} />
                  <TooltipContent side="right">{`${KIND_LABELS[line.kind]}: ${title}`}</TooltipContent>
                </Tooltip>
              ) : (
                <Tip text={title}>
                  {lineButton(
                    <>
                      {node}
                      <span className="truncate">{title}</span>
                    </>,
                  )}
                </Tip>
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
