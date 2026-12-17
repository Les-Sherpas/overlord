import { type Citation, type CiteSource, useComposer } from "@overlord/core/chat/cite";
import { GitForkIcon, TextQuoteIcon } from "lucide-react";
import { type RefObject, useEffect, useState } from "react";
import { BUTTON_ROOM, CLIP, clamp } from "@/components/cite/geometry";
import { Button } from "@/components/ui/button";
import { useIsMobile } from "@/components/ui/use-mobile";

type Picked = {
  readonly excerpt: string;
  readonly source: CiteSource;
  /** The selection's centre and edges in the frame's own coordinates, and the frame's width. */
  readonly centre: number;
  readonly top: number;
  readonly bottom: number;
  readonly width: number;
  /** Room under the selection, down to the foot of the view, in px. */
  readonly room: number;
};

/** The message row a node sits in, when the node is inside that row's own text (never a quote it carries). */
function rowOf(node: Node | null): HTMLElement | null {
  const el = node instanceof HTMLElement ? node : (node?.parentElement ?? null);
  return el?.closest("[data-cite-text]")?.closest<HTMLElement>("[data-cite-author]") ?? null;
}

function sourceOf(row: HTMLElement): CiteSource {
  const at = row.dataset.citeAt;
  return {
    at: at === undefined ? null : Number(at),
    author: row.dataset.citeAuthor ?? "",
    key: row.dataset.citeKey ?? null,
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
    room: view.bottom - box.bottom,
    source: sourceOf(row),
    top: box.top - at.top,
    width: at.width,
  };
}

/**
 * A Cite button under text the user selects in one message. Pressing it puts the excerpt in the composer at once and
 * clears the selection; the composer's box takes the focus (the chat's `ComposerContext` does that), where the user
 * writes about it. Below the selection, so a touch screen's own menu above it stays clear; over it when the view's foot
 * leaves no room. The buttons stand in one row (`actions`), so another can sit beside Cite.
 */
export function CiteSelection({
  frame,
  log,
  onSpinoff,
}: {
  readonly frame: RefObject<HTMLDivElement | null>;
  readonly log: RefObject<HTMLDivElement | null>;
  /** Opens a spin-off on the selection; the button shows on the desktop app only (not below the phone breakpoint). */
  readonly onSpinoff?: ((quote: Citation) => void) | undefined;
}) {
  const phone = useIsMobile();
  const { cite } = useComposer();
  const [picked, setPicked] = useState<Picked | null>(null);
  useEffect(() => {
    const update = () => {
      setPicked(
        log.current === null || frame.current === null ? null : pick(log.current, frame.current),
      );
    };
    const view = log.current;
    document.addEventListener("selectionchange", update);
    view?.addEventListener("scroll", update, { passive: true });
    return () => {
      document.removeEventListener("selectionchange", update);
      view?.removeEventListener("scroll", update);
    };
  }, [frame, log]);
  if (picked === null) {
    return null;
  }
  const below = picked.room >= BUTTON_ROOM;
  return (
    <div className={CLIP}>
      <div
        className="pointer-events-auto absolute flex -translate-x-1/2 gap-1.5"
        data-slot="cite-actions"
        style={{
          left: clamp(picked.centre, 80, picked.width),
          top: below ? picked.bottom + 6 : picked.top - 38,
        }}
      >
        <Button
          className="shadow-md pointer-coarse:h-11"
          onClick={() => {
            cite({ excerpt: picked.excerpt, source: picked.source });
            document.getSelection()?.removeAllRanges();
            setPicked(null);
          }}
          // Pressing it must not drop the selection before the click reads it.
          onPointerDown={(event) => event.preventDefault()}
          size="sm"
          variant="outline"
        >
          <TextQuoteIcon aria-hidden="true" />
          Cite
        </Button>
        {onSpinoff === undefined || phone ? null : (
          <Button
            className="shadow-md"
            onClick={() => {
              onSpinoff({ excerpt: picked.excerpt, source: picked.source });
              document.getSelection()?.removeAllRanges();
              setPicked(null);
            }}
            onPointerDown={(event) => event.preventDefault()}
            size="sm"
            variant="outline"
          >
            <GitForkIcon aria-hidden="true" />
            Spin-off
          </Button>
        )}
      </div>
    </div>
  );
}
