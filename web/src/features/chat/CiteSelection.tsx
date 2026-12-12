import { type CiteSource, useComposer } from "@overlord/core/chat/cite";
import { cn } from "cn";
import { TextQuoteIcon } from "lucide-react";
import { type RefObject, useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { CommentField } from "./CommentField";

/** The comment field's width, and the most room it takes under or over the selection, in px. */
export const FIELD_WIDTH = 320;
export const FIELD_ROOM = 120;

type Picked = {
  readonly excerpt: string;
  readonly source: CiteSource;
  /** The selection's centre and edges in the frame's own coordinates, and the frame's size. */
  readonly centre: number;
  readonly top: number;
  readonly bottom: number;
  readonly width: number;
  readonly height: number;
  /** How far the log had scrolled when this was read: an open field follows the text as it scrolls. */
  readonly scroll: number;
  /** Room under the selection, down to the foot of the view, in px. */
  readonly room: number;
  /** The log's visible band in the frame's own coordinates: the field shows only while its text is inside it. */
  readonly viewTop: number;
  readonly viewBottom: number;
};

/** The message row a node sits in, when the node is inside that row's own text (never a quote it carries). */
function rowOf(node: Node | null): HTMLElement | null {
  const el = node instanceof HTMLElement ? node : (node?.parentElement ?? null);
  return el?.closest("[data-cite-text]")?.closest<HTMLElement>("[data-cite-author]") ?? null;
}

function sourceOf(row: HTMLElement): CiteSource {
  const at = row.dataset["citeAt"];
  return {
    at: at === undefined ? null : Number(at),
    author: row.dataset["citeAuthor"] ?? "",
    key: row.dataset["citeKey"] ?? null,
  };
}

/** The selection, when it lies in one message's text inside `log` and in view; null otherwise. */
function pick(log: HTMLElement, frame: HTMLElement): Picked | null {
  const selection = document.getSelection();
  if (selection === null || selection.isCollapsed || selection.rangeCount === 0) {
    return null;
  }
  const row = rowOf(selection.anchorNode);
  if (row === null || row !== rowOf(selection.focusNode) || !log.contains(row)) {
    return null;
  }
  const excerpt = selection.toString().trim();
  if (excerpt === "") {
    return null;
  }
  const box = selection.getRangeAt(0).getBoundingClientRect();
  const view = log.getBoundingClientRect();
  if (box.bottom < view.top || box.top > view.bottom) {
    return null;
  }
  const at = frame.getBoundingClientRect();
  return {
    bottom: box.bottom - at.top,
    centre: box.left + box.width / 2 - at.left,
    excerpt,
    height: at.height,
    room: view.bottom - box.bottom,
    scroll: log.scrollTop,
    source: sourceOf(row),
    top: box.top - at.top,
    viewBottom: view.bottom - at.top,
    viewTop: view.top - at.top,
    width: at.width,
  };
}

/** `centre` kept far enough from the frame's edges that a box `size` wide, centred on it, stays inside. */
export function clamp(centre: number, size: number, width: number): number {
  const half = Math.min(size, width - 16) / 2 + 8;
  return Math.min(Math.max(centre, half), width - half);
}

/**
 * The log's own box, clipping what it holds and letting every pointer through: the Cite button and its comment field
 * follow the text as it scrolls, and never draw past the log over the header, the composer or the bar around it. Over
 * the navigator (`z-pane-popover` against its `z-float`) and under every overlay (`z-overlay`).
 */
export const CLIP = "pointer-events-none absolute inset-0 z-pane-popover overflow-hidden";

/**
 * A Cite button under text the user selects in one message. Pressing it turns it into a comment field at the same place:
 * Save puts the excerpt in the composer with the comment (none when left empty), Cancel drops it. Below the selection,
 * so a touch screen's own menu above it stays clear; over it when the view's foot leaves no room. The field hides while
 * its text is scrolled out of view, and comes back with its draft when the text does.
 */
export function CiteSelection({
  frame,
  log,
}: {
  readonly frame: RefObject<HTMLDivElement | null>;
  readonly log: RefObject<HTMLDivElement | null>;
}) {
  const { cite } = useComposer();
  const [picked, setPicked] = useState<Picked | null>(null);
  /** The excerpt being commented on: the selection is gone once the field has focus, so it is kept here. */
  const [writing, setWriting] = useState<Picked | null>(null);
  const [scroll, setScroll] = useState(0);
  useEffect(() => {
    const update = () => {
      setPicked(
        log.current === null || frame.current === null ? null : pick(log.current, frame.current),
      );
    };
    const view = log.current;
    const scrolled = () => {
      setScroll(view?.scrollTop ?? 0);
      update();
    };
    document.addEventListener("selectionchange", update);
    view?.addEventListener("scroll", scrolled, { passive: true });
    return () => {
      document.removeEventListener("selectionchange", update);
      view?.removeEventListener("scroll", scrolled);
    };
  }, [frame, log]);
  if (writing !== null) {
    const shift = writing.scroll - scroll;
    const below = writing.room >= FIELD_ROOM;
    const close = () => setWriting(null);
    // The text scrolled out of the view takes the field with it: hidden, not closed, so the draft is kept.
    const away =
      writing.bottom + shift < writing.viewTop || writing.top + shift > writing.viewBottom;
    return (
      <div className={CLIP}>
        <div
          className={cn(
            "pointer-events-auto absolute -translate-x-1/2 rounded-lg bg-popover p-2 text-popover-foreground shadow-md ring-1 ring-foreground/10",
            away && "invisible",
          )}
          inert={away}
          style={{
            left: clamp(writing.centre, FIELD_WIDTH, writing.width),
            width: Math.min(FIELD_WIDTH, writing.width - 16),
            ...(below
              ? { top: writing.bottom + shift + 6 }
              : { bottom: writing.height - writing.top - shift + 6 }),
          }}
        >
          <CommentField
            label="Comment on the cited excerpt"
            onCancel={close}
            onSave={(comment) => {
              cite({
                excerpt: writing.excerpt,
                source: writing.source,
                ...(comment === "" ? {} : { comment }),
              });
              close();
            }}
          />
        </div>
      </div>
    );
  }
  if (picked === null) {
    return null;
  }
  const below = picked.room >= 44;
  return (
    <div className={CLIP}>
      <Button
        className="pointer-events-auto absolute -translate-x-1/2 shadow-md pointer-coarse:h-11"
        onClick={() => {
          setScroll(log.current?.scrollTop ?? 0);
          setWriting(picked);
          document.getSelection()?.removeAllRanges();
          setPicked(null);
        }}
        // Pressing it must not drop the selection before the click reads it.
        onPointerDown={(event) => event.preventDefault()}
        size="sm"
        style={{
          left: clamp(picked.centre, 80, picked.width),
          top: below ? picked.bottom + 6 : picked.top - 38,
        }}
        variant="outline"
      >
        <TextQuoteIcon aria-hidden="true" />
        Cite
      </Button>
    </div>
  );
}
