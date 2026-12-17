import type { TranscriptEntry } from "@overlord/api/events";
import type { Turn } from "@overlord/core/chat/fold";
import { type NavLine, outlineOf, titleRefs } from "@overlord/core/chat/navigator/entries";
import { currentIndex } from "@overlord/core/chat/navigator/layout";
import { useTitles } from "@overlord/core/chat/navigator/useTitles";
import type { MinimapLook } from "@overlord/core/reading/reading";
import {
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
} from "@overlord/core/tokens/motion";
import { TableOfContentsIcon } from "lucide-react";
import { m } from "motion/react";
import { type RefObject, useEffect, useLayoutEffect, useMemo, useState } from "react";
import { PAGE_MARGIN } from "@/components/page/PageHeader";
import { Button } from "@/components/ui/button";
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet";
import { Contents, lineTitle } from "./Contents";
import { Legend } from "./kinds";
import { MINIMAP_MAX, MINIMAP_MIN, Minimap } from "./Minimap";
import { jumpTo, useLogLayout, useScrollTop } from "./measureLog";
import { navigatorText } from "./navigator.i18n";

/** The room the contents keep from the panel's left edge, and from the reading column on their right. */
export const NAV_EDGE = 12;
export const NAV_GAP = 12;
/** The gutter the contents need for their titles. */
export const CONTENTS_GUTTER = 200;
/** The contents as a spine of icons: a node's 24 px on its axis, 12 px each side. */
export const ICONS_WIDTH = 48;
/** The narrowest gutter the icons fit in, between the edge and the gap. */
export const ICONS_GUTTER = NAV_EDGE + ICONS_WIDTH + NAV_GAP;
/**
 * The narrowest gutter the minimap fits in: its narrowest, then the page's margin before the reading column. The
 * margin on its left is the page's own, between the panel's edge and the log's frame.
 */
export const MINIMAP_GUTTER = MINIMAP_MIN + PAGE_MARGIN;

/**
 * How the navigator draws for a gutter `gutter` wide: the minimap or the contents with their titles in it, the contents
 * as a spine of icons where their titles do not fit (their titles stay each line's name), else behind the button that
 * opens the sheet.
 */
export function fitOf(mode: "contents" | "minimap", gutter: number): "column" | "icons" | "sheet" {
  if (gutter < (mode === "minimap" ? MINIMAP_GUTTER : ICONS_GUTTER)) {
    return "sheet";
  }
  return mode === "contents" && gutter < CONTENTS_GUTTER ? "icons" : "column";
}

/**
 * The column's width in a gutter `gutter` wide: the icons' own, else all the gutter between the edge and the gap; the
 * minimap's all the gutter but the page's margin before the reading column, up to its widest.
 */
export function columnWidth(mode: "contents" | "minimap", gutter: number): number {
  if (mode === "minimap") {
    return Math.min(MINIMAP_MAX, gutter - PAGE_MARGIN);
  }
  return fitOf(mode, gutter) === "icons" ? ICONS_WIDTH : gutter - NAV_EDGE - NAV_GAP;
}

/**
 * Where the column starts, from the log's left edge: the minimap at it, the page's margin from the panel's edge as
 * the composer is above the context bar, whatever room it leaves before the text; the contents `NAV_GAP` short of the
 * reading column.
 */
export function columnLeft(mode: "contents" | "minimap", width: number, gutter: number): number {
  return mode === "minimap" ? 0 : gutter - width - NAV_GAP;
}

/**
 * How far from the log's left edge the text and the message box start once the navigator draws a column: past the
 * minimap and the page's margin, past the contents' gutter; nothing for the button, which sits in the log's own margin.
 */
export function reserveOf(
  mode: "contents" | "minimap",
  gutter: number,
  fit: "column" | "icons" | "sheet",
): number {
  if (fit === "sheet") {
    return 0;
  }
  return mode === "minimap" ? columnWidth(mode, gutter) + PAGE_MARGIN : gutter;
}

/**
 * How far the panel `frame` sits in runs below `frame`: the composer's height. The navigator reaches that far down, so
 * it spans the whole panel, to just above the context bar, whatever the composer's height.
 */
function useBelow(frame: RefObject<HTMLElement | null> | undefined): number {
  const [below, setBelow] = useState(0);
  useLayoutEffect(() => {
    let sizes: ResizeObserver | null = null;
    let raf = 0;
    // The elements are read afresh each time: the frame's ref may attach a frame after this effect first runs, and the
    // composer below it grows and shrinks, so the panel the navigator reaches down to is re-measured, never cached.
    const read = () => {
      const el = frame?.current;
      const panel = el?.parentElement;
      if (el == null || panel == null) {
        return;
      }
      setBelow(
        Math.max(
          0,
          Math.round(panel.getBoundingClientRect().bottom - el.getBoundingClientRect().bottom),
        ),
      );
    };
    // The observer is wired once the frame and its panel exist; until then the next frame tries again, so a frame that
    // attaches after this effect never leaves the navigator stuck at the log's bottom.
    const attach = () => {
      const el = frame?.current;
      const panel = el?.parentElement;
      if (el == null || panel == null) {
        raf = requestAnimationFrame(attach);
        return;
      }
      sizes = new ResizeObserver(read);
      sizes.observe(el);
      sizes.observe(panel);
      read();
    };
    attach();
    window.addEventListener("resize", read);
    return () => {
      cancelAnimationFrame(raf);
      sizes?.disconnect();
      window.removeEventListener("resize", read);
    };
  }, [frame]);
  return below;
}

/**
 * The room the navigator's column takes left of the reading column, `reserve` px, as `--nav-reserve` on the page's own
 * `.reading` root: the log (Fluid) and the message box below it start past the column.
 */
function useNavReserve(log: RefObject<HTMLDivElement | null>, reserve: number): void {
  useEffect(() => {
    const root = log.current?.closest<HTMLElement>(".reading");
    if (root == null || reserve === 0) {
      return;
    }
    root.style.setProperty("--nav-reserve", `${reserve}px`);
    return () => {
      root.style.removeProperty("--nav-reserve");
    };
  }, [log, reserve]);
}

/**
 * The conversation's navigator, drawn beside `log`: in the empty gutter left of the reading column when it is wide
 * enough (a table of contents, or a minimap), else a button that opens the contents in a sheet from the bottom, as on
 * a phone. Titles are a model's once overlordd has kept them, else a cut of the message's own words.
 */
export function Navigator({
  session,
  project,
  log,
  frame,
  turns,
  hidden,
  streaming,
  mode,
  look,
  fluid,
  onButton,
  loadEarlier,
}: {
  readonly session: string;
  readonly project: string;
  readonly log: RefObject<HTMLDivElement | null>;
  /** The element the navigator is positioned in: the panel it sits in runs on below it, and the navigator with it. */
  readonly frame?: RefObject<HTMLElement | null>;
  readonly turns: readonly Turn[];
  /** The user's messages the conversation draws nothing for. */
  readonly hidden: (entry: TranscriptEntry) => boolean;
  /** The entry keys of the messages still streaming: their titles are asked for once persisted. */
  readonly streaming: ReadonlySet<string>;
  readonly mode: "contents" | "minimap";
  /** How the minimap draws, in minimap mode. */
  readonly look?: MinimapLook | undefined;
  /** The log has no measure cap (Width: Fluid): its gutter is what Normal would leave. */
  readonly fluid: boolean;
  /** Told whether the button that opens the sheet shows, so the log keeps room for it below its last row. */
  readonly onButton: (shown: boolean) => void;
  /**
   * Reads the page above what the log holds, keeping the reader's place; given only while there is one and none is
   * being read. The minimap reads pages above until it fills its column.
   */
  readonly loadEarlier?: (() => void) | undefined;
}) {
  const outline = useMemo(() => outlineOf(turns, hidden), [turns, hidden]);
  // A streamed token rebuilds the turns but adds no row: the log is measured again when a row comes or goes, and its
  // ResizeObserver catches a row that grows.
  const rows = useMemo(
    () => turns.map((t) => (t.kind === "one" ? t.row.key : t.key)).join("\n"),
    [turns],
  );
  const layout = useLogLayout(log, rows, fluid);
  const below = useBelow(frame);
  const scrollTop = useScrollTop(log);
  const [open, setOpen] = useState(false);
  // The marks as drawn: redrawn when one comes, goes or changes kind, not on each token.
  const marksDrawn = useMemo(
    () => outline.marks.map((m) => `${m.kind}|${m.key}`).join("\n"),
    [outline.marks],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: `marksDrawn` is what the marks draw; a token makes a new array of the same marks.
  const marks = useMemo(() => outline.marks, [marksDrawn]);
  const tops = useMemo(
    () => outline.sections.map((s) => layout.boxes.get(s.key)?.top ?? 0),
    [outline.sections, layout.boxes],
  );
  const current = currentIndex(tops, scrollTop);
  const jump = (key: string) => {
    if (log.current !== null) {
      jumpTo(log.current, key);
    }
  };
  // Nothing until the log is measured, so a wide screen never flashes the narrow pane's button.
  const measured = layout.view > 0;
  const fit = fitOf(mode, layout.gutter);
  const button = measured && outline.sections.length > 0 && fit === "sheet";
  // The contents title every line; the minimap names only the sections, so it asks for nothing else.
  const everyLine = mode === "contents" || button;
  const refs = useMemo(
    () => titleRefs(everyLine ? outline.lines : outline.sections, streaming),
    [everyLine, outline.lines, outline.sections, streaming],
  );
  const titles = useTitles(session, project, refs, true);
  const sectionTitles = useMemo(
    () => outline.sections.map((s) => lineTitle(s, titles)),
    [outline.sections, titles],
  );
  useEffect(() => {
    onButton(button);
    return () => onButton(false);
  }, [button, onButton]);
  const shown = measured && outline.sections.length > 0;
  // A minimap with no section in the pages held draws nothing at all: the pages above may hold one.
  const blankMap = measured && mode === "minimap" && fit === "column" && !shown;
  useEffect(() => {
    if (blankMap) {
      loadEarlier?.();
    }
  }, [blankMap, loadEarlier]);
  const reserve = shown ? reserveOf(mode, layout.gutter, fit) : 0;
  useNavReserve(log, reserve);
  if (!shown) {
    return null;
  }
  if (!button) {
    const width = columnWidth(mode, layout.gutter);
    // The column runs the whole panel's height, top of the log to the composer's bottom, so it keeps the composer's own
    // margin above the context bar. It arrives 8 px from the left as it fades in (150 ms) and fades out in 100 ms.
    return (
      <m.nav
        animate={{ opacity: 1, x: 0 }}
        aria-label={navigatorText("navigator")}
        className="absolute top-0 z-float flex flex-col"
        exit={{
          opacity: 0,
          x: -8,
          transition: { duration: MOTION_FAST_S, ease: MOTION_EASE_MOVE },
        }}
        initial={{ opacity: 0, x: -8 }}
        style={{ bottom: -below, left: columnLeft(mode, width, layout.gutter), width }}
        transition={{ duration: MOTION_DURATION_S, ease: MOTION_EASE }}
      >
        {mode === "minimap" ? (
          <Minimap
            className="min-h-0 flex-1"
            current={current}
            layout={layout}
            log={log}
            loadEarlier={loadEarlier}
            look={look}
            marks={marks}
            scrollTop={scrollTop}
            sections={outline.sections}
            titles={sectionTitles}
            width={width}
          />
        ) : (
          <Contents
            className="min-h-0 flex-1"
            compact={fit === "icons"}
            current={current}
            jump={jump}
            lines={outline.lines}
            titles={titles}
          />
        )}
      </m.nav>
    );
  }
  return (
    <ContentsSheet
      current={current}
      jump={jump}
      lines={outline.lines}
      open={open}
      setOpen={setOpen}
      titles={titles}
    />
  );
}

/**
 * The navigator where the pane is too narrow for its column: a button, bottom left, that opens the contents in a sheet
 * from the bottom, as on a phone. A line jumps to its row and closes the sheet. `open` is the navigator's, so a pane
 * that widens and narrows again finds the sheet as it left it.
 */
function ContentsSheet({
  current,
  jump,
  lines,
  open,
  setOpen,
  titles,
}: {
  readonly current: number;
  readonly jump: (key: string) => void;
  readonly lines: readonly NavLine[];
  readonly open: boolean;
  readonly setOpen: (open: boolean) => void;
  readonly titles: ReadonlyMap<string, string>;
}) {
  return (
    <>
      <Button
        aria-label={navigatorText("contentsOf")}
        className="absolute bottom-3 left-3 z-float rounded-md shadow-md pointer-coarse:size-11"
        onClick={() => setOpen(true)}
        size="icon-sm"
        variant="outline"
      >
        <TableOfContentsIcon aria-hidden="true" />
      </Button>
      <Sheet onOpenChange={setOpen} open={open}>
        <SheetContent className="max-h-[80dvh] gap-2 pb-4" side="bottom">
          <SheetHeader>
            <SheetTitle>{navigatorText("contents")}</SheetTitle>
            <SheetDescription>{navigatorText("tap")}</SheetDescription>
          </SheetHeader>
          <Contents
            className="max-h-[50dvh] px-2"
            current={current}
            jump={(key) => {
              setOpen(false);
              jump(key);
            }}
            lines={lines}
            titles={titles}
          />
          <Legend className="px-4 sm:grid sm:grid-cols-2" />
        </SheetContent>
      </Sheet>
    </>
  );
}
