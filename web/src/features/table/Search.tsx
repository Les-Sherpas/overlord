import { SETTLE_MS } from "@overlord/core/announce";
import { searchPlaceholder, useSettledText } from "@overlord/core/table/searchBox";
import { cn } from "cn";
import { SearchIcon, XIcon } from "lucide-react";
import { useRef } from "react";
import { flushSync } from "react-dom";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { usePageKeys, useSingleKeys } from "@/lib/keys";
import { useMediaQuery } from "@/lib/media";
import { COMPACT_ICON } from "./compact";
import { tableText } from "./table.i18n";

/**
 * The search box: `/` focuses it from anywhere on the page; Escape clears it, and on an empty box leaves it. On a touch
 * screen the label drops its leading `/`, a key there is no keyboard to press. Compact, it is a magnifier button until
 * opened; open, it takes the whole row, and on a phone the page title steps aside for it, until it is closed
 * or left empty. Folded, the field is not drawn at all, so neither Tab nor a screen reader lands on a field no one can
 * see: the magnifier is the way in for the keyboard as for the finger, and `/` opens the bar before it focuses the field.
 */
export function Search({
  value,
  label,
  settle,
  onOpen,
  onChange,
}: {
  readonly value: string;
  readonly label: string;
  /** A search the server answers: the typed text reaches `onChange` once typing rests, not on every key. */
  readonly settle: boolean;
  readonly onOpen: (open: boolean) => void;
  readonly onChange: (q: string) => void;
}) {
  const [typed, type, clear] = useSettledText(value, settle ? SETTLE_MS : 0, onChange);
  const box = useRef<HTMLInputElement>(null);
  const magnifier = useRef<HTMLButtonElement>(null);
  // The bar opens before the field takes the focus: folded, the field is not drawn, and a phone raises its keyboard
  // only for a focus given in the tap itself.
  const openAndFocus = () => {
    flushSync(() => onOpen(true));
    box.current?.focus();
  };
  // `/` focuses the search from anywhere on the page, under `pageKey`'s rules.
  usePageKeys("/", (event) => {
    event.preventDefault();
    openAndFocus();
  });
  const coarse = useMediaQuery("(pointer: coarse)");
  // The `/` hint only while `/` works, which the owner may have turned off; a phone's placeholder has no use for it.
  const slash = useSingleKeys();
  return (
    <>
      {/* Drawn only on a compact bar while the search is folded: the way in there, for the pointer and the keyboard. */}
      <Button
        aria-label={tableText("search")}
        className={cn("@3xl/toolbar:hidden group-data-[search=open]/bar:hidden", COMPACT_ICON)}
        onClick={openAndFocus}
        ref={magnifier}
        size="icon-header"
        variant="ghost"
      >
        <SearchIcon />
      </Button>
      <div
        className="relative flex min-w-0 flex-1 items-center @3xl/toolbar:w-64 @3xl/toolbar:min-w-32 @3xl/toolbar:shrink @max-3xl/toolbar:group-data-[search=closed]/bar:hidden"
        data-slot="list-search"
      >
        <SearchIcon
          aria-hidden="true"
          className="pointer-events-none absolute left-2.5 size-4 text-subtle-foreground"
        />
        <Input
          aria-keyshortcuts={slash ? "/" : undefined}
          aria-label={tableText("search")}
          className="pl-8"
          onBlur={() => {
            if (typed === "") {
              onOpen(false);
            }
          }}
          onChange={(e) => type(e.target.value)}
          onFocus={() => onOpen(true)}
          onKeyDown={(e) => {
            if (e.key !== "Escape") {
              return;
            }
            if (typed !== "") {
              clear();
              return;
            }
            // Leaving an empty box folds a compact bar: the focus goes back to the magnifier that stands for it, where
            // one is drawn, so the keyboard keeps its place.
            const field = e.currentTarget;
            flushSync(() => onOpen(false));
            magnifier.current?.focus();
            if (document.activeElement === field) {
              field.blur();
            }
          }}
          placeholder={searchPlaceholder(label, slash, coarse)}
          ref={box}
          size="header"
          value={typed}
        />
      </div>
      <Button
        aria-label={tableText("closeSearch")}
        className={cn(
          "hidden @max-3xl/toolbar:group-data-[search=open]/bar:inline-flex",
          COMPACT_ICON,
        )}
        onClick={() => {
          clear();
          onOpen(false);
          box.current?.blur();
        }}
        // The field keeps the focus until the click lands, so its blur does not fold the bar under the pointer; the
        // click then lets go of it, so no keystroke goes to a folded field. The keyboard closes with Escape, and Tab
        // leaves the field for the next control, never for this button, which folds away with the bar.
        onPointerDown={(e) => e.preventDefault()}
        tabIndex={-1}
        size="icon-header"
        variant="ghost"
      >
        <XIcon />
      </Button>
    </>
  );
}
