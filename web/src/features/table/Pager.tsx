import { pageCount, pageList } from "@overlord/core/table/pages";
import { cn } from "cn";
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  ChevronsLeftIcon,
  ChevronsRightIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { usePageKeys } from "@/lib/keys";
import { tableText } from "./table.i18n";

/** Keys that hold their own left and right: a tab strip's arrows move between its tabs. */
const OWN_ARROWS = '[role="tablist"], [role="slider"], [role="radiogroup"]';

/**
 * `[` and ← step back a page, `]` and → forward, under `pageKey`'s rules (shortcuts on, not while typing, not under a
 * dialog or a menu); the arrows not where a control moves on them itself.
 */
function usePagerKeys(page: number, pages: number, onPage: (page: number) => void): void {
  usePageKeys(["[", "]", "arrowleft", "arrowright"], (event) => {
    const own = event.target instanceof Element && event.target.closest(OWN_ARROWS) !== null;
    const back = event.key === "[" || (!own && event.key === "ArrowLeft");
    const forward = event.key === "]" || (!own && event.key === "ArrowRight");
    const to = back ? page - 1 : forward ? page + 1 : 0;
    if (to >= 1 && to <= pages) {
      event.preventDefault();
      onPage(to);
    }
  });
}

/**
 * A server-paged list's pager: which rows are on screen of how many (`51–100 of 383`), First, Previous, the page
 * numbers, Next and Last, and the rows per page. Sticky at the bottom of the page's scroll while the list runs past it,
 * so it sits right under the last row once that row is on screen. On a phone it does not stick: the 61px bar would be
 * a second permanent strip over a short screen's list, and a phone's list ends under the thumb anyway. A narrow page
 * keeps the steps and says `3 / 8`. It bleeds through the page scroller's padding (`PAGE_MARGIN`: `-mx-4`, `-bottom-4`, `-mb-4`): a sticky box stops at
 * the scroller's content edge, so `bottom-0` would float a margin above the window's bottom strip.
 */
export function Pager({
  page,
  size,
  sizes,
  total,
  noun,
  loading = false,
  onPage,
  onSize,
  className,
}: {
  readonly page: number;
  readonly size: number;
  readonly sizes: readonly number[];
  readonly total: number;
  /** The rows' word, for `count` of them ("todos"). */
  readonly noun: (count: number) => string;
  /** The page asked for is still on its way (the one before stays on screen meanwhile). */
  readonly loading?: boolean;
  readonly onPage: (page: number) => void;
  readonly onSize: (size: number) => void;
  readonly className?: string;
}) {
  const pages = pageCount(total, size);
  usePagerKeys(page, pages, onPage);
  const from = total === 0 ? 0 : (page - 1) * size + 1;
  const to = Math.min(total, page * size);
  const step = (label: string, target: number, icon: ReactNode, wide = false) => (
    <Button
      aria-label={label}
      className={cn("pointer-coarse:size-11", wide && "max-sm:hidden")}
      disabled={target < 1 || target > pages || target === page}
      onClick={() => onPage(target)}
      size="icon-sm"
      title={label}
      variant="ghost"
    >
      {icon}
    </Button>
  );
  return (
    <nav
      aria-busy={loading}
      aria-label={tableText("pages")}
      className={cn(
        "@container/pager sticky -bottom-4 z-float -mx-4 -mb-4 flex items-center gap-2 border-t border-border-faint bg-background px-4 py-2 text-sm max-md:static",
        className,
      )}
    >
      <p
        aria-live="polite"
        className="mr-auto whitespace-nowrap text-muted-foreground tabular-nums"
      >
        {tableText.rich("countOf", {
          noun: noun(total),
          shown: (
            <span className="font-medium text-foreground">
              {from}–{to}
            </span>
          ),
          total,
        })}
      </p>
      <Select
        onValueChange={(v: string | null) => v !== null && onSize(Number(v))}
        value={String(size)}
      >
        <SelectTrigger
          aria-label={tableText("rowsPerPage")}
          className="@max-md/pager:hidden pointer-coarse:data-[size=sm]:h-11"
          size="sm"
        >
          <SelectValue>{(v: string | null) => tableText("perPage", { n: v ?? size })}</SelectValue>
        </SelectTrigger>
        <SelectContent>
          {sizes.map((n) => (
            <SelectItem key={n} value={String(n)}>
              {tableText("perPage", { n })}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <div className="flex items-center gap-0.5">
        {step(tableText("firstPage"), 1, <ChevronsLeftIcon />, true)}
        {step(tableText("previousPage"), page - 1, <ChevronLeftIcon />)}
        <ol className="flex items-center gap-0.5 @max-xl/pager:hidden">
          {pageList(page, pages).map((p) =>
            typeof p !== "number" ? (
              <li
                aria-hidden="true"
                className="w-6 text-center text-muted-foreground"
                // i18n-ignore: a React key
                key={`gap${p.after}`}
              >
                …
              </li>
            ) : (
              <li key={p}>
                <Button
                  // i18n-ignore: an ARIA token
                  aria-current={p === page ? "page" : undefined}
                  aria-label={tableText("page", { n: p })}
                  className="min-w-8 px-2 tabular-nums pointer-coarse:h-11 aria-[current=page]:bg-accent aria-[current=page]:font-semibold aria-[current=page]:text-foreground"
                  onClick={() => onPage(p)}
                  size="sm"
                  variant="ghost"
                >
                  {p}
                </Button>
              </li>
            ),
          )}
        </ol>
        <span className="px-2 whitespace-nowrap text-muted-foreground tabular-nums @xl/pager:hidden">
          <span className="sr-only">{tableText("pageShort")}</span>
          {page} / {pages}
        </span>
        {step(tableText("nextPage"), page + 1, <ChevronRightIcon />)}
        {step(tableText("lastPage"), pages, <ChevronsRightIcon />, true)}
      </div>
    </nav>
  );
}
