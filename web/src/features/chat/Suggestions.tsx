import type { FileNotice } from "@overlord/core/chat/FileMention";
import type { Suggestion } from "@overlord/core/chat/suggestion";
import { cn } from "cn";
import { type CSSProperties, Fragment } from "react";

/** A completion popup's surface and placement: under or over the line, at the word, full width on a phone. */
const POPUP =
  "absolute z-pane-popover max-w-full rounded-lg bg-popover text-sm text-popover-foreground shadow-md ring-1 ring-foreground/10 max-sm:left-0! max-sm:w-full";

/**
 * Where the completions sit, in px within the box that holds the textarea: their left edge, and either their top (below
 * the line being typed) or their bottom (above it, when the page has no room below). Null before it is measured.
 */
export type SuggestionsAnchor =
  | { readonly left: number; readonly top: number }
  | { readonly left: number; readonly bottom: number };

/**
 * Where a popup sits, as the CSS variables its classes read: the left edge (or the bottom, above the line) is a
 * variable, not an inline style, so a phone's full-width rule still wins over it.
 */
function atAnchor(anchor: SuggestionsAnchor | null): CSSProperties {
  if (anchor === null) {
    return {};
  }
  return "top" in anchor
    ? ({ "--popup-left": `${anchor.left}px`, "--popup-top": `${anchor.top}px` } as CSSProperties)
    : ({
        "--popup-left": `${anchor.left}px`,
        "--popup-bottom": `${anchor.bottom}px`,
      } as CSSProperties);
}

/**
 * The completions of the word being typed, `highlight` marked, at the caret like an editor's: under the line, its left
 * edge at the `/`, `@` or `$` that opened them (the full width on a phone). A mouse press chooses one without leaving
 * the text.
 */
export function Suggestions({
  anchor,
  id,
  label,
  items,
  highlight,
  choose,
}: {
  readonly anchor: SuggestionsAnchor | null;
  readonly id: string;
  readonly label: string;
  readonly items: readonly Suggestion[];
  readonly highlight: number;
  readonly choose: (item: Suggestion) => void;
}) {
  return (
    <div
      aria-label={label}
      className={cn(
        POPUP,
        "left-(--popup-left) top-(--popup-top) bottom-(--popup-bottom) max-h-64 w-90 overflow-y-auto",
        anchor === null && "invisible",
      )}
      id={id}
      role="listbox"
      style={atAnchor(anchor)}
    >
      {items.map((item, index) => (
        <Fragment key={item.key}>
          {item.group !== undefined && item.group !== items[index - 1]?.group ? (
            <div
              className="px-2 pt-1.5 pb-0.5 text-xs text-muted-foreground first:pt-0.5"
              role="presentation"
            >
              {item.group}
            </div>
          ) : null}
          <div
            aria-selected={index === highlight}
            className={cn(
              "flex cursor-default items-baseline gap-2 rounded-md px-2 py-1 pointer-coarse:py-3",
              index === highlight && "bg-accent text-accent-foreground",
            )}
            id={`${id}-${index}`}
            onMouseDown={(event) => {
              event.preventDefault();
              choose(item);
            }}
            role="option"
            tabIndex={-1}
          >
            <span className="font-mono whitespace-nowrap">{item.label}</span>
            {item.detail === undefined ? null : (
              <span className="min-w-0 truncate text-xs text-muted-foreground pointer-coarse:line-clamp-2 pointer-coarse:whitespace-normal">
                {item.detail}
              </span>
            )}
          </div>
        </Fragment>
      ))}
    </div>
  );
}

/** What stands where the `@` list would be when it has no rows: that nothing matches, or why the files could not be read. */
export function SuggestionsNotice({
  anchor,
  notice,
}: {
  readonly anchor: SuggestionsAnchor | null;
  readonly notice: FileNotice;
}) {
  return (
    <div
      className={cn(
        POPUP,
        "left-(--popup-left) top-(--popup-top) bottom-(--popup-bottom) w-90 px-3 py-2",
        notice.kind === "error" ? "text-destructive" : "text-muted-foreground",
        anchor === null && "invisible",
      )}
      role="status"
      style={atAnchor(anchor)}
    >
      {notice.text}
    </div>
  );
}
