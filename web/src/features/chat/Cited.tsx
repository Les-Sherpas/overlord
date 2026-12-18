import {
  type ArtifactSource,
  type Citation,
  commentOf,
  isArtifactSource,
  isItemSource,
  isMessageSource,
  isNoteSource,
  partOf,
  USER,
} from "@overlord/core/chat/cite";
import { clockTime } from "@overlord/core/time";
import { cn } from "cn";
import { ArrowUpRightIcon, QuoteIcon, XIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Textarea } from "@/components/atoms/Textarea";
import { Markdown, NoImage } from "@/components/organisms/Markdown";
import { useArtifactOpener } from "@/features/artifacts/opener";
import { scrollBehavior } from "@/lib/motion";
import { ChipText } from "./Chip";
import { flashRow } from "./flash";
import { userScrolls } from "./useStickToBottom";

/** Characters an excerpt shows before "More": in a sent message, and in the composer, where it is clamped tighter. */
const CLAMP_CHARS = 240;
const TIGHT_CHARS = 140;

/** The row a citation's source is drawn in, found by its entry key; null when it is out of view. */
function citedRow(key: string | null): HTMLElement | null {
  return key === null
    ? null
    : document.querySelector<HTMLElement>(`[data-cite-key="${CSS.escape(key)}"]`);
}

/** Scroll to the cited message and flash it, so the user sees which one it was. */
function showCited(key: string | null): void {
  const row = citedRow(key);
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

const CAPTION_BUTTON =
  "truncate rounded-sm underline-offset-2 outline-none hover:text-foreground hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 pointer-coarse:py-2";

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
    <button
      className={cn(CAPTION_BUTTON, "inline-flex min-w-0 items-center gap-0.5")}
      onClick={() => openArtifact(from.id, from.selector)}
      title="Open the artifact at this part"
      type="button"
    >
      <span className="truncate">{source}</span>
      <ArrowUpRightIcon aria-hidden="true" className="size-3 shrink-0" />
    </button>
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
      <button
        className={CAPTION_BUTTON}
        onClick={() => showCited(from.key)}
        title="Show the cited message"
        type="button"
      >
        {source}
      </button>
    );
  }
  return <span className="truncate">{source}</span>;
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
  const [open, setOpen] = useState(false);
  const comment = commentOf(citation);
  const tight = remove !== undefined;
  const long =
    citation.excerpt.length > (tight ? TIGHT_CHARS : CLAMP_CHARS) ||
    (onComment === undefined && comment.length > TIGHT_CHARS);
  const from = citation.source;
  let source: string;
  if (isArtifactSource(from)) {
    source = `Artifact ${from.title} · ${partOf(from)}`;
  } else if (isNoteSource(from)) {
    source = `Note ${from.id}`;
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
  } else if (comment !== "") {
    remark = (
      <p
        className={cn(
          "whitespace-pre-wrap text-foreground text-sm [overflow-wrap:anywhere]",
          !open && "line-clamp-2",
        )}
      >
        <ChipText text={comment} />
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
            size="icon-xs"
            variant="ghost"
          >
            <XIcon />
          </Button>
        )}
      </figcaption>
      {citation.excerpt === "" ? null : (
        <blockquote
          className={cn(
            "text-foreground/80 [overflow-wrap:anywhere]",
            isNoteSource(citation.source) ? "[--chat-para:0.4em]" : "whitespace-pre-wrap",
            !open && (tight ? "line-clamp-2" : "line-clamp-3"),
          )}
        >
          {isNoteSource(citation.source) ? (
            <Markdown breaks image={NoImage} text={citation.excerpt} />
          ) : (
            citation.excerpt
          )}
        </blockquote>
      )}
      {remark}
      {long ? (
        <button
          className="w-fit text-muted-foreground underline-offset-2 hover:text-foreground hover:underline pointer-coarse:py-2"
          onClick={() => setOpen(!open)}
          type="button"
        >
          {open ? "Less" : "More"}
        </button>
      ) : null}
    </figure>
  );
}
