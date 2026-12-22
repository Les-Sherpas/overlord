import type { MainState } from "@overlord/core/shell/mainState";
import { useNotAnswering } from "@overlord/core/shell/notAnswering";
import type { RailLink } from "@overlord/core/shell/useShell";
import { Link } from "@tanstack/react-router";
import { cn } from "cn";
import { MenuIcon, MessageSquareIcon } from "lucide-react";
import { useEffect } from "react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { StatusDot } from "@/components/atoms/StatusDot";
import { SheetTrigger } from "@/components/molecules/Sheet";
import { useSidebar } from "@/components/organisms/Sidebar";
import { asksWord } from "./asksWord";
import { MAIN_DOT } from "./RailDot";
import { RailIcon } from "./SidebarRailPanel";
import { installSteadyTaps } from "./steadyTaps";

/** The pages a phone's tab bar carries after the home; the rest are in the rail's sheet, which every page heads with. */
const TABBED: readonly string[] = ["/tasks", "/messages"];

const TAB =
  "relative flex min-h-14 min-w-0 flex-col items-center justify-center gap-0.5 px-1 text-2xs font-medium text-muted-foreground data-active:shadow-active-bar-top focus-visible:outline-offset-[-2px]";

/** A count on a tab's icon: a small square badge over the icon's top right. */
const TAB_COUNT = "absolute -top-1 left-[calc(50%+0.25rem)] h-4 min-w-4 px-1 tabular-nums";

/** A tab's icon, on the accent fill while its page is current. */
function tabIcon(current: boolean): string {
  return cn(
    "relative flex h-7 w-12 items-center justify-center rounded-sm [&_svg]:size-4",
    current && "bg-accent text-accent-foreground",
  );
}

/**
 * A phone's tabs along the bottom, in the thumb's reach: the main session's chat under the vocabulary's word for it
 * (its state on the icon's dot), the sessions and the inbox with the counts the rail gives them (the attention count
 * takes precedence on the icon; the item's name says both counts), then More, which opens
 * the rail's sheet with the other pages. A tab is current on its page and on the pages under it (`section`: Sessions
 * on another session's chat). Whether overlordd answers is no page: More carries a warn dot while it does not, the
 * sheet it opens says it in words, and so does the not-answering banner. From `md` up the rail is always there and the
 * bar is gone.
 */
export function TabBar({
  project,
  links,
  main,
  mainWord,
  home,
  pathname,
  section,
  todosOn,
}: {
  readonly project: string;
  readonly links: readonly RailLink[];
  readonly main: MainState;
  readonly mainWord: string;
  readonly home: boolean;
  readonly pathname: string;
  readonly section: string;
  /** Whether the todos are on: their tab goes while they are not. */
  readonly todosOn: boolean;
}) {
  const { mobileSheet, openMobile } = useSidebar();
  const silent = useNotAnswering() !== null;
  // This bar stands down while the composer's box has the focus: a tap on a control keeps it there (`steadyTaps`), so
  // the bar does not come back and slide the control out from under the finger.
  useEffect(() => installSteadyTaps(), []);
  // The Messages tab goes while the todos are off, since the page it opens has nothing to list: the rail keeps its item,
  // whose page says how to turn them on.
  const tabs = links.filter(
    (link) => TABBED.includes(link.to) && (link.to !== "/messages" || todosOn),
  );
  return (
    <nav
      aria-label="Sections"
      // One equal column per tab, the Messages' only while the todos are on. Implicit columns, not a template: WebKit
      // kept a column's old width when the template's count changed in place. Gone on touch while the cursor is in the
      // chat's composer box (a button or chip taking focus raises no keyboard), and whenever a keyboard is up
      // (`data-keyboard`, `lib/visualViewport`): the box, its Send and the thread need the room the tabs would take.
      className="grid shrink-0 auto-cols-[minmax(0,1fr)] grid-flow-col border-t bg-sidebar pb-[env(safe-area-inset-bottom)] md:hidden pointer-coarse:[body:has([data-composer]_textarea:focus)_&]:hidden [:root[data-keyboard]_&]:hidden [&>*+*]:border-l [&>*+*]:border-border-faint"
    >
      <Link
        aria-current={home ? "page" : undefined}
        className={cn(TAB, home && "text-accent-foreground")}
        data-active={home || undefined}
        search={{ project }}
        to="/"
      >
        <span aria-hidden="true" className={tabIcon(home)}>
          <MessageSquareIcon />
          {/* Working or down only: an idle dot repeats the header's state and reads as an unexplained mark. */}
          {main.tone === "idle" ? null : (
            <StatusDot
              {...MAIN_DOT[main.tone]}
              className={cn(
                "absolute right-3.5 bottom-1 ring-2",
                home ? "ring-accent" : "ring-sidebar",
              )}
            />
          )}
          {main.asks === 0 ? null : (
            <Badge className={TAB_COUNT} variant="warn">
              {main.asks}
            </Badge>
          )}
        </span>
        <span className="max-w-full truncate">{mainWord}</span>
        <span className="sr-only">
          {main.asks === 0 ? null : `, ${asksWord(main.asks)}`}, {main.state}
        </span>
      </Link>
      {tabs.map((link) => {
        const current = section === link.to;
        const attention = link.alarm > 0;
        const count = attention ? link.alarm : (link.count ?? 0);
        const said = link.words ?? (count === 0 ? null : String(count));
        return (
          <Link
            // The page itself is `page`; a page under it (another session's chat under Sessions) is `true`, so the
            // lit tab says it holds where the user is.
            aria-current={pathname === link.to ? "page" : current ? "true" : undefined}
            className={cn(TAB, current && "text-accent-foreground")}
            // Lit on its page and the pages under it, as the rail marks its item.
            data-active={current || undefined}
            key={link.to}
            search={{ project }}
            to={link.to}
          >
            <span aria-hidden="true" className={tabIcon(current)}>
              <RailIcon to={link.to} />
              {count === 0 ? null : (
                <Badge
                  className={cn(TAB_COUNT, !attention && "bg-card font-normal text-foreground")}
                  variant={attention ? "destructive" : "outline"}
                >
                  {count}
                </Badge>
              )}
            </span>
            <span className="max-w-full truncate">{link.label}</span>
            {said === null ? null : <span className="sr-only">, {said}</span>}
          </Link>
        );
      })}
      <SheetTrigger
        aria-expanded={openMobile}
        className={cn(TAB, openMobile && "text-accent-foreground")}
        data-active={openMobile || undefined}
        handle={mobileSheet}
        render={<Button variant="bare" />}
      >
        <span aria-hidden="true" className={tabIcon(openMobile)}>
          <MenuIcon />
          {silent ? (
            <StatusDot
              className={cn(
                "absolute right-3.5 bottom-1 ring-2",
                openMobile ? "ring-accent" : "ring-sidebar",
              )}
              tone="warn"
            />
          ) : null}
        </span>
        <span className="max-w-full truncate">More</span>
        {silent ? <span className="sr-only">, overlord isn't answering</span> : null}
      </SheetTrigger>
    </nav>
  );
}
