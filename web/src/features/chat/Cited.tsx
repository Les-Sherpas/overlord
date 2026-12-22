import {
  type ArtifactSource,
  type Citation,
  commentOf,
  isArtifactSource,
  isItemSource,
  isMessageSource,
  partOf,
  USER,
} from "@overlord/core/chat/cite";
import { clockTime } from "@overlord/core/time";
import { cn } from "cn";
import { ArrowUpRightIcon, QuoteIcon, XIcon } from "lucide-react";
import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Textarea } from "@/components/atoms/Textarea";
import { Tip } from "@/components/atoms/Tooltip";
import { useArtifactOpener } from "@/features/artifacts/opener";
import { useReading } from "@/features/reading/reading";
import { scrollBehavior } from "@/lib/motion";
import { ChipText } from "./Chip";
import { flashRow } from "./flash";
import { userScrolls } from "./useStickToBottom";
import { revealRow } from "./useTranscriptWindow";

/** Scroll to the cited message and flash it, so the user sees which one it was: drawn first if the log left it out. */
function showCited(key: string | null): void {
  const row = key === null ? null : revealRow("data-cite-key", key);
  if (row === null) {
    return;
  }
  const log = row.closest<HTMLElement>('[role="log"]');
  if (log !== null) {
    userScrolls(log);
  }
  row.scrollIntoView({ behavior: scrollBehavior(), block: "center" });
  flashRow(row);
}

const CAPTION_BUTTON = "inline-block truncate rounded-sm pointer-coarse:py-2";

/** An artifact citation's source line in a sent message: opens the artifact in the dock at the cited part. */
function ArtifactCaption({
  from,
  source,
}: {
  readonly from: ArtifactSource;
  readonly source: string;
}) {
  const openArtifact = useArtifactOpener();
  if (openArtifact === null) {
    return <span className="truncate">{source}</span>;
  }
  return (
    <Tip text="Open the artifact at this part">
      <Button
        className={cn(CAPTION_BUTTON, "inline-flex min-w-0 items-center gap-0.5")}
        size="flush"
        variant="subtle"
        onClick={() => openArtifact(from.id, from.selector)}
      >
        <span className="truncate">{source}</span>
        <ArrowUpRightIcon aria-hidden="true" className="size-3 shrink-0" />
      </Button>
    </Tip>
  );
}

/** A citation's source line: a button in a sent message to the cited message, or to the cited part of an artifact. */
function Caption({
  citation,
  jump,
  source,
}: {
  readonly citation: Citation;
  readonly jump: boolean;
  readonly source: string;
}) {
  const from = citation.source;
  if (jump && isArtifactSource(from)) {
    return <ArtifactCaption from={from} source={source} />;
  }
  if (jump && isMessageSource(from) && from.key !== null) {
    return (
      <Tip text="Show the cited message">
        <Button
          className={CAPTION_BUTTON}
          onClick={() => showCited(from.key)}
          size="flush"
          variant="subtle"
        >
          {source}
        </Button>
      </Tip>
    );
  }
  return <span className="truncate">{source}</span>;
}

/** Measure the collapsed excerpt and note at their rendered width, not by character count. */
function useCitationDisclosure(excerpt: string, note: string, tight: boolean) {
  const [open, setOpen] = useState(false);
  const [clipped, setClipped] = useState(false);
  const quoteRef = useRef<HTMLQuoteElement>(null);
  const noteRef = useRef<HTMLParagraphElement>(null);
  const { font } = useReading();
  // Text, the composer clamp and the reading face can change hidden lines without resizing the visible box.
  // biome-ignore lint/correctness/useExhaustiveDependencies: remeasure after the clamped content or its typography changes.
  useLayoutEffect(() => {
    if (open) {
      return;
    }
    const quote = quoteRef.current;
    const remark = noteRef.current;
    const measure = () => {
      setClipped(
        (quote !== null && quote.scrollHeight > quote.clientHeight) ||
          (remark !== null && remark.scrollHeight > remark.clientHeight),
      );
    };
    measure();
    if (quote === null && remark === null) {
      return;
    }
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    if (quote !== null) {
      observer?.observe(quote);
    }
    if (remark !== null) {
      observer?.observe(remark);
    }
    // A font swap can change what fits without resizing the clamp. Wait for layout with the loaded face.
    const fonts = document.fonts;
    let active = true;
    let pending = false;
    const onFontLoad = () => {
      if (pending) {
        return;
      }
      pending = true;
      void fonts.ready.then(() => {
        pending = false;
        if (active) {
          measure();
        }
      });
    };
    fonts?.addEventListener("loading", onFontLoad);
    if (fonts?.status === "loading") {
      onFontLoad();
    }
    return () => {
      active = false;
      observer?.disconnect();
      fonts?.removeEventListener("loading", onFontLoad);
    };
  }, [open, excerpt, note, tight, font]);
  return { canToggle: open || clipped, noteRef, open, quoteRef, setOpen };
}

/**
 * One cited excerpt: who said it and when, the excerpt, then the user's comment on it, both clamped with "More".
 * `remove` draws the composer's remove button and clamps the excerpt tighter; `onComment` makes the comment an editable
 * field (the composer's), written right under the excerpt; `jump` makes the source line a button to the cited message.
 */
export function Cited({
  citation,
  jump,
  remove,
  onComment,
  focusNote,
}: {
  readonly citation: Citation;
  readonly jump?: boolean;
  readonly remove?: () => void;
  readonly onComment?: (comment: string) => void;
  readonly focusNote?: boolean;
}) {
  const tight = remove !== undefined;
  const note = onComment === undefined ? commentOf(citation) : "";
  const { canToggle, noteRef, open, quoteRef, setOpen } = useCitationDisclosure(
    citation.excerpt,
    note,
    tight,
  );
  const from = citation.source;
  let source: string;
  if (isArtifactSource(from)) {
    source = `Artifact ${from.title} · ${partOf(from)}`;
  } else if (isItemSource(from)) {
    source = `${from.what === "approval" ? "Approval" : from.what === "card" ? "Card" : "Question"} %${from.ref}`;
  } else {
    source = `${from.author === USER ? "You" : from.author}${from.at === null ? "" : ` · ${clockTime(from.at)}`}`;
  }
  let remark: ReactNode = null;
  if (onComment !== undefined) {
    remark = (
      <Textarea
        autoFocus={focusNote}
        aria-label={`Your note on the citation of ${source}`}
        className="mt-1 max-h-[4lh] min-h-0 overflow-y-auto px-2 py-1 text-sm"
        data-slot="cite-note"
        onChange={(event) => onComment(event.target.value)}
        placeholder="Add a note on this passage"
        rows={1}
        value={citation.comment ?? ""}
      />
    );
  } else if (note !== "") {
    remark = (
      <p
        ref={noteRef}
        className={cn(
          "whitespace-pre-wrap text-foreground text-sm [overflow-wrap:anywhere]",
          !open && "line-clamp-2",
        )}
      >
        <ChipText text={note} />
      </p>
    );
  }
  return (
    <figure className="flex min-w-0 flex-col gap-0.5 border-l-2 border-primary/50 py-0.5 pl-3 text-xs">
      <figcaption className="flex min-w-0 items-center gap-1.5 text-muted-foreground">
        <QuoteIcon aria-hidden="true" className="size-3 shrink-0" />
        <Caption citation={citation} jump={jump === true} source={source} />
        {remove === undefined ? null : (
          <Button
            aria-label={`Remove the citation of ${source}`}
            className="ml-auto pointer-coarse:size-8"
            onClick={remove}
            size="inline"
            iconOnly
            variant="ghost"
          >
            <XIcon />
          </Button>
        )}
      </figcaption>
      {citation.excerpt === "" ? null : (
        <blockquote
          ref={quoteRef}
          className={cn(
            "whitespace-pre-wrap text-foreground/80 [overflow-wrap:anywhere]",
            !open && (tight ? "line-clamp-2" : "line-clamp-3"),
          )}
        >
          {citation.excerpt}
        </blockquote>
      )}
      {remark}
      {canToggle ? (
        <Button
          aria-expanded={open}
          className="w-fit pointer-coarse:py-2"
          size="flush"
          variant="subtle"
          onClick={() => setOpen((was) => !was)}
        >
          {open ? "Less" : "More"}
        </Button>
      ) : null}
    </figure>
  );
}
