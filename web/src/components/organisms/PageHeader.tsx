import { cn } from "cn";
import { ChevronLeftIcon } from "lucide-react";
import { createContext, type ReactNode, type Ref, use } from "react";
import { Button } from "@/components/atoms/Button";
import { heightVar } from "@/lib/heightVar";
import { useIsMobile } from "@/lib/useIsMobile";

/**
 * The header line every region's head sits on (the page's, the Brief's, a side panel's, the Brief rail's top cell): 48px
 * with its rule included, 56px on a phone, so every rule along the top of the window falls on the same pixel row.
 */
export const HEADER_BAR = "h-12 border-b border-border max-md:h-14";

/** Where a head's title and controls start and end: the page's own padding, so a title meets its content's edge. */
export const HEADER_INSET = "px-4";

/** The page's margin round its content, in pixels: under the composer, and between the chat panel's edge and its minimap. */
export const PAGE_MARGIN = 16;

/** What the shell draws at a page header's outer edge; the header, a shared component, cannot import features. */
type HeaderEdge = {
  /** The notifications' bell, drawn on a phone only. */
  readonly bell: ReactNode;
  /** The Questions button: what waits on the owner, drawn on every page just before the dock's button. */
  readonly questions: ReactNode;
  /** The Blockers button: what holds the workspace's tasks, drawn right after Questions. */
  readonly blockers: ReactNode;
  /** The Pins button: the messages the user pinned, drawn right after Blockers. */
  readonly messagePins: ReactNode;
  /** The dock's button. */
  readonly dockToggle: ReactNode;
};

/** The shell provides the edge controls; a page drawn outside it has none. */
export const HeaderEdgeContext = createContext<HeaderEdge>({
  bell: null,
  blockers: null,
  dockToggle: null,
  messagePins: null,
  questions: null,
});

/** Keeps `--page-header` on the page at the bar's height: a table's column header sticks under it. */
const measure = heightVar("--page-header");

/**
 * Every page's header bar, built the same on every page and always one line: on the card surface over its rule,
 * the page's title (its one title: the app draws no top bar) and, on a list page, the list's `toolbar` filling the rest
 * of the line; narrow, the toolbar folds itself to icons. At its outer edge sit the Questions button (`QuestionsButton`), the Blockers button (`BlockersButton`) and the dock's button (the shell's `DockToggle`), drawn
 * only while the right dock is not on screen, and on a phone the notifications' bell (`NotifyBell`). Nothing else rides
 * in the bar: a phone's way to the rail is the tab bar's More, in the thumb's reach, not a second button up here that
 * would take the title's room. It sticks to the top of the page's scroll, so the title and the toolbar stay in view down
 * a long list.
 * `back`: a screen below the page's own (a phone's settings section) puts its way back before the title, a chevron, so
 * it stays in view down a long screen.
 */
export function PageHeader({
  title,
  toolbar,
  headingId,
  headingRef,
  back,
  compactToolbar = false,
  actions,
}: {
  readonly title: ReactNode;
  readonly toolbar?: ReactNode;
  readonly headingId?: string;
  /** The heading takes focus when the page moves it there (after the last ask is answered, a lane emptied). */
  readonly headingRef?: Ref<HTMLHeadingElement>;
  readonly back?: { readonly label: string; readonly onBack: () => void };
  /** The toolbar is a few fixed-size controls: on a phone the title takes the rest of the line instead of half. */
  readonly compactToolbar?: boolean;
  /** The page's own head actions, drawn first in the edge group: one button family with Questions and the dock's. */
  readonly actions?: ReactNode;
}) {
  const phone = useIsMobile();
  const edge = use(HeaderEdgeContext);
  return (
    // On a phone an open search takes the whole line: the title steps aside until it closes. A sticky offset counts
    // from inside the scroller's padding: `-top-4` puts the bar flush with the scroller's top edge, as `-mt-4` does.
    <header
      className={`sticky -top-4 z-float -mx-4 -mt-4 flex ${HEADER_BAR} ${HEADER_INSET} shrink-0 items-center gap-x-6 bg-card max-md:gap-x-1 max-md:has-[[data-search=open]]:*:data-[slot=page-title]:hidden`}
      ref={measure}
    >
      {/* On a phone the toolbar's icons keep their full width (`DataTable`'s `useHeldWidth`) and a one-word title fits
          beside them, 4px apart; where it cannot, the title truncates rather than sit under them. A long title
          truncates at most to half the bar, and only when a toolbar shares it. A `compactToolbar` keeps its
          min-content and never grows, so there the title takes the rest of the line, as it does alone. Alone, the
          title has the line, up to the bell, and truncates at its end; its inline-size containment keeps a long title
          from widening the page (its text would otherwise count in the page's narrowest width). */}
      <div
        className={`flex min-w-0 items-center gap-1 ${toolbar === undefined || compactToolbar ? "max-md:flex-1 max-md:[contain:inline-size]" : "max-md:max-w-1/2"}`}
        data-slot="page-title"
      >
        {back === undefined ? null : (
          <Button
            aria-label={back.label}
            className="-ml-2 shrink-0 border-transparent bg-transparent pointer-coarse:-ml-3.5"
            onClick={back.onBack}
            size="icon-header"
            variant="ghost"
          >
            <ChevronLeftIcon />
          </Button>
        )}
        {/* The terminal's block cursor, parked before the title: the page you are on. Static; it never blinks. */}
        <span aria-hidden="true" className="mr-1 h-3.5 w-1.5 shrink-0 bg-primary max-md:hidden" />
        {/* Alone on a phone, a long title takes two lines of the bar's 56px before it is cut: the end of
            "Set up a workspace for /perso/garden" is what tells one project from another. */}
        <h1
          className={`min-w-0 truncate rounded-sm text-sm font-semibold outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring ${toolbar === undefined ? "max-md:line-clamp-2 max-md:whitespace-normal max-md:leading-tight max-md:wrap-anywhere" : ""}`}
          id={headingId}
          ref={headingRef}
          tabIndex={-1}
        >
          {title}
        </h1>
      </div>
      {toolbar === undefined ? null : (
        <div
          className={cn("min-w-36 flex-1 max-md:min-w-auto", compactToolbar && "max-md:flex-none")}
        >
          {toolbar}
        </div>
      )}
      {/* A phone's bell rides at the outer edge beside the dock's button; at the desk it is in the rail. */}
      <div className="ml-auto flex shrink-0 items-center gap-1 empty:hidden">
        {actions}
        {phone ? edge.bell : null}
        {edge.questions}
        {edge.blockers}
        {edge.messagePins}
        {edge.dockToggle}
      </div>
    </header>
  );
}
