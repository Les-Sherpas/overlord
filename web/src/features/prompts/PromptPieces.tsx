import { messageOf } from "@overlord/api/errors";
import { locale } from "@overlord/core/i18n/language";
import {
  groupsOf,
  type PromptPiece,
  promptSize,
  type ShownGroups,
  type SourceGroup,
  shownPieces,
  useShownGroups,
} from "@overlord/core/prompts/finalPrompt";
import { CopyIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Toggle } from "@/components/ui/toggle";
import { copyText } from "@/lib/copy";
import { postNotice } from "@/lib/notify";
import { promptsText } from "./prompts.i18n";

/** A piece longer than `FOLD_OVER` lines shows its first `FOLDED_LINES` and offers the rest: omp's base prompt alone runs to hundreds. */
const FOLD_OVER = 20;
const FOLDED_LINES = 12;

/** The meta line's words: 11px, muted, mono like the rest. */
export const META = "text-2xs text-muted-foreground";

function PieceText({ text }: { readonly text: string }) {
  // The newlines that join one source to the next are the prompt's layout, not the piece's text.
  const shown = text.replace(/^\n+|\n+$/gu, "");
  const lines = shown.split("\n");
  const [open, setOpen] = useState(false);
  const folds = lines.length > FOLD_OVER;
  const folded = folds && !open;
  return (
    <div className="min-w-0">
      <pre className="font-mono text-xs leading-5 break-words whitespace-pre-wrap text-foreground">
        {folded ? lines.slice(0, FOLDED_LINES).join("\n") : shown}
      </pre>
      {folds ? (
        <Button className="mt-1" onClick={() => setOpen(!open)} size="xs" variant="ghost">
          {open ? promptsText("showLess") : promptsText("showAll", { n: lines.length })}
        </Button>
      ) : null}
    </div>
  );
}

/**
 * The prompt's pieces in reading order, each under its source. In a narrow dock the source sits above the text; given
 * the room (Full screen, a settings pane), it is a column of its own beside it.
 */
export function PromptPieceList({ pieces }: { readonly pieces: readonly PromptPiece[] }) {
  if (pieces.length === 0) {
    return <p className={`${META} px-3 py-2`}>{promptsText("nothingShown")}</p>;
  }
  return (
    <ol className="@container min-w-0">
      {pieces.map((piece) => (
        <li
          className="grid min-w-0 scroll-mt-2 gap-1 border-t border-border-faint px-3 py-2 first:border-t-0 @2xl:grid-cols-[16rem_minmax(0,1fr)] @2xl:gap-4"
          data-piece={piece.key}
          key={piece.key}
        >
          <div className={`${META} flex min-w-0 flex-col @2xl:pt-0.5`}>
            <span className="truncate font-medium" title={piece.label}>
              {piece.label}
            </span>
            {piece.detail === null ? null : (
              <span className="truncate" title={piece.detail}>
                {piece.detail}
              </span>
            )}
          </div>
          <PieceText text={piece.text} />
        </li>
      ))}
    </ol>
  );
}

/** A prompt view's pieces, then its tools: every piece its filter counts and its list draws; none before it is read. */
export function piecesWithTools(
  view: { readonly pieces: readonly PromptPiece[]; readonly tools: readonly PromptPiece[] } | null,
): readonly PromptPiece[] {
  return [...(view?.pieces ?? []), ...(view?.tools ?? [])];
}

/** Tools folded under one line: there are dozens, and each is one piece. `title` names them, `note` adds a fact. */
export function ToolsLayer({
  tools,
  title,
  note,
}: {
  readonly tools: readonly PromptPiece[];
  readonly title: string;
  readonly note?: string;
}) {
  if (tools.length === 0) {
    return null;
  }
  return (
    <details className="scroll-mt-2 border-t border-border" data-layer="tools">
      <summary className="cursor-pointer px-3 py-2 text-xs font-medium text-muted-foreground hover:text-foreground">
        {title} · <span className="tabular-nums">{tools.length}</span>
        {note === undefined ? null : <span className="font-normal"> · {note}</span>}
      </summary>
      <PromptPieceList pieces={tools} />
    </details>
  );
}

const GROUP_WORDS = {
  mcp: "groupMcp",
  omp: "groupOmp",
  overlord: "groupOverlord",
  repo: "groupRepo",
  skills: "groupSkills",
  tools: "groupTools",
} as const satisfies Record<SourceGroup, string>;

/** The Show filter: one toggle per source group present, with its piece count; hiding one hides its pieces. */
export function SourceFilter({
  pieces,
  filter,
}: {
  readonly pieces: readonly PromptPiece[];
  readonly filter: ShownGroups;
}) {
  const groups = groupsOf(pieces);
  if (groups.length < 2) {
    return null;
  }
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset would draw a border and a legend the row has no room for.
    <div
      aria-label={promptsText("showSources")}
      className="flex flex-wrap items-center gap-1"
      role="group"
    >
      <span className={`${META} mr-1`}>{promptsText("show")}</span>
      {groups.map((group) => (
        <Toggle
          aria-label={promptsText("groupPieces", { group: promptsText(GROUP_WORDS[group]) })}
          key={group}
          onPressedChange={() => filter.toggle(group)}
          pressed={filter.shown.has(group)}
          size="row"
          variant="outline"
        >
          {promptsText(GROUP_WORDS[group])}
          <span className="text-muted-foreground tabular-nums">
            {pieces.filter((piece) => piece.group === group).length}
          </span>
        </Toggle>
      ))}
    </div>
  );
}

/** The pieces the filter keeps, and the filter itself. */
export function useFilteredPieces(pieces: readonly PromptPiece[]) {
  const filter = useShownGroups();
  return { filter, shown: shownPieces(pieces, filter.shown) };
}

/** `text`'s size in the header's words: lines and kilobytes, tabular. */
export function SizeLine({ text }: { readonly text: string }) {
  const { lines, bytes } = promptSize(text);
  return (
    <span className={`${META} tabular-nums`}>
      {promptsText("size", {
        kb: (bytes / 1024).toLocaleString(locale(), {
          maximumFractionDigits: 1,
          minimumFractionDigits: 1,
          useGrouping: false,
        }),
        lines,
      })}
    </span>
  );
}

/** Copies `text`, saying so, or saying why not (no clipboard outside a secure context). */
export function CopyButton({ text, what }: { readonly text: string; readonly what: string }) {
  const copy = () =>
    void copyText(text).then(
      () =>
        postNotice({
          area: promptsText("area"),
          kind: "success",
          title: promptsText("copied", { what }),
        }),
      (error: unknown) =>
        postNotice({
          area: promptsText("area"),
          body: messageOf(error),
          kind: "error",
          title: promptsText("copyFailed", { what }),
        }),
    );
  return (
    <Button className="text-muted-foreground" onClick={copy} size="sm" variant="outline">
      <CopyIcon aria-hidden="true" />
      {promptsText("copy")}
    </Button>
  );
}
