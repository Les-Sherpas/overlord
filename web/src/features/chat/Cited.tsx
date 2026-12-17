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
import { plainTaskRefs } from "@overlord/core/chat/tasks";
import { clockTime } from "@overlord/core/time";
import { cn } from "cn";
import { ArrowUpRightIcon, QuoteIcon, XIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { CommentField } from "@/components/cite/CommentField";
import { Markdown, NoImage } from "@/components/Markdown";
import { Button } from "@/components/ui/button";
import { useArtifactOpener } from "@/features/artifacts/opener";
import { scrollBehavior } from "@/lib/motion";
import { ChipText } from "./Chip";
import { flashRow } from "./flash";
import { transcriptText } from "./transcript.i18n";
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
      title={transcriptText("openArtifact")}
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
        title={transcriptText("showCited")}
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
 * `remove` draws the composer's remove button and clamps the excerpt tighter; `edit` makes the comment a button that
 * opens it for editing (or adds one); `jump` makes the source line a button to the cited message.
 */
export function Cited({
  citation,
  edit,
  jump,
  remove,
}: {
  readonly citation: Citation;
  readonly edit?: (comment: string) => void;
  readonly jump?: boolean;
  readonly remove?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const comment = commentOf(citation);
  const tight = remove !== undefined;
  const long =
    citation.excerpt.length > (tight ? TIGHT_CHARS : CLAMP_CHARS) || comment.length > TIGHT_CHARS;
  const from = citation.source;
  let source: string;
  if (isArtifactSource(from)) {
    source = transcriptText("artifactSource", { part: partOf(from), title: from.title });
  } else if (isNoteSource(from)) {
    source = transcriptText("noteSource", { id: from.id });
  } else if (isItemSource(from)) {
    source = transcriptText(
      from.what === "approval"
        ? "itemApproval"
        : from.what === "card"
          ? "itemCard"
          : "itemQuestion",
      { ref: from.ref },
    );
  } else {
    source = `${from.author === USER ? transcriptText("you") : from.author}${from.at === null ? "" : ` · ${clockTime(from.at)}`}`;
  }
  let remark: ReactNode = null;
  if (editing && edit !== undefined) {
    remark = (
      <CommentField
        initial={comment}
        label={transcriptText("commentOn", { source })}
        onCancel={() => setEditing(false)}
        onSave={(next) => {
          edit(next);
          setEditing(false);
        }}
      />
    );
  } else if (edit !== undefined) {
    remark = (
      <button
        className={cn(
          "w-fit max-w-full rounded-sm text-left text-sm underline-offset-2 outline-none hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 pointer-coarse:py-2",
          comment === "" ? "text-muted-foreground" : "text-foreground",
        )}
        onClick={() => setEditing(true)}
        title={comment === "" ? undefined : transcriptText("editComment")}
        type="button"
      >
        {comment === "" ? (
          transcriptText("addComment")
        ) : (
          <span
            className={cn("whitespace-pre-wrap [overflow-wrap:anywhere]", !open && "line-clamp-2")}
          >
            {/* Inside a button, so a reference is its label, never a nested link. */}
            {plainTaskRefs(comment)}
          </span>
        )}
      </button>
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
            aria-label={transcriptText("removeCitation", { source })}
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
          {transcriptText(open ? "less" : "more")}
        </button>
      ) : null}
    </figure>
  );
}
