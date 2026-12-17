import { StreamStateContext, useChangeStream } from "@overlord/api/shell/useChangeStream";
import { chatSessionOf } from "@overlord/core/links";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { MainState } from "@overlord/core/shell/mainState";
import { useNotAnswering } from "@overlord/core/shell/notAnswering";
import { type RailLink, useShell } from "@overlord/core/shell/useShell";
import { Link, useRouterState } from "@tanstack/react-router";
import { cn } from "cn";
import { MenuIcon, MessageSquareIcon } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import { HeaderEdgeContext, PAGE_MARGIN } from "@/components/page/PageHeader";
import { RoutePending } from "@/components/RouteError";
import { SidebarInset, SidebarProvider, useSidebar } from "@/components/ui/sidebar";
import { useIsMobile } from "@/components/ui/use-mobile";
import { AgentCounts } from "@/features/agentCounts/AgentCounts";
import { CatFloorClaim, CatStripGate } from "@/features/cats/CatStripGate";
import { DockFrame } from "@/features/dock/Dock";
import { DockToggle } from "@/features/dock/DockToggle";
import { ShellDock } from "@/features/dock/ShellDock";
import { NotifyBell } from "@/features/notify/Bell";
import { NotifyShell } from "@/features/notify/NotifyShell";
import { ProcessCount } from "@/features/processes/ProcessCount";
import { QuestionsButton } from "@/features/questions/QuestionsButton";
import { Usage } from "@/features/usage/Usage";
import { useFollowPanelLanguage } from "@/lib/language";
import { checkForNewBuild } from "@/pwa";
import { asksWord } from "./asksWord";
import { Footer } from "./Footer";
import { MainOffline } from "./MainOffline";
import { NotAnswering } from "./NotAnswering";
import { NoWorkspace } from "./NoWorkspace";
import { DOT } from "./railIndicators";
import { RailIcon, SidebarRailPanel } from "./SidebarRailPanel";
import { StatusStrip } from "./StatusStrip";
import { useOpenSettings } from "./settingsUrl";
import { shellText } from "./shell.i18n";
import { installSteadyTaps } from "./steadyTaps";

/** The rail's mobile sheet is modal: a page change would leave it covering what came. */
function CloseRailOnNavigate() {
  const { isMobile, setOpenMobile } = useSidebar();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  // biome-ignore lint/correctness/useExhaustiveDependencies: the route change is the trigger.
  useEffect(() => {
    if (isMobile) setOpenMobile(false);
  }, [pathname, isMobile, setOpenMobile]);
  return null;
}

/** The pages a phone's tab bar carries after the home; the rest are in the rail's sheet, which every page heads with. */
/** What every page header draws at its outer edge: the notifications' bell on a phone, the Questions button and the dock's button. */
const HEADER_EDGE = {
  bell: <NotifyBell variant="header" />,
  dockToggle: <DockToggle />,
  questions: <QuestionsButton />,
};

const TABBED: readonly string[] = ["/tasks", "/messages"];

/**
 * The shell's frame: fixed to what the screen shows (`lib/visualViewport`), so with an iOS keyboard up the page ends
 * right above it, composer and Send included, instead of running on under it.
 */
export const SHELL_FRAME =
  "fixed inset-x-0 top-(--viewport-top) h-(--viewport-height) min-h-0 flex-col bg-card";

const TAB =
  "relative flex min-h-14 min-w-0 flex-col items-center justify-center gap-0.5 px-1 text-2xs font-medium text-muted-foreground data-active:shadow-[inset_0_2px_0_var(--primary)] outline-none focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:ring-inset";

/** A tab's icon, on the accent fill while its page is current. */
function tabIcon(current: boolean): string {
  return cn(
    "relative flex h-7 w-12 items-center justify-center rounded-sm [&_svg]:size-4",
    current && "bg-accent text-accent-foreground",
  );
}

/**
 * A phone's tabs along the bottom, in the thumb's reach: the main session's chat under the vocabulary's word for it
 * (its state on the icon's dot), the sessions and the inbox with the counts the rail gives them (the count turns danger
 * while a session needs attention, the item's name says so), then More, which opens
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
  const { openMobile, setOpenMobile } = useSidebar();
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
      aria-label={shellText("sections")}
      // One equal column per tab, the Messages' only while the todos are on. Implicit columns, not a template: WebKit
      // kept a column's old width when the template's count changed in place. Gone on touch while the cursor is in the
      // chat's composer box (a button or chip taking focus raises no keyboard), and whenever a keyboard is up
      // (`data-keyboard`, `lib/visualViewport`): the box, its Send and the thread need the room the tabs would take.
      className="grid shrink-0 auto-cols-[minmax(0,1fr)] grid-flow-col border-t bg-sidebar pb-[env(safe-area-inset-bottom)] md:hidden pointer-coarse:[body:has([data-composer]_textarea:focus)_&]:hidden [:root[data-keyboard]_&]:hidden [&>*+*]:border-l [&>*+*]:border-border-faint"
    >
      <Link
        // i18n-ignore: an ARIA token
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
            <span
              className={cn(
                "absolute right-3.5 bottom-1 size-2 rounded-full ring-2",
                home ? "ring-accent" : "ring-sidebar",
                DOT[main.tone],
              )}
            />
          )}
          {main.asks === 0 ? null : (
            <span className="absolute -top-1 left-[calc(50%+0.25rem)] h-4 min-w-4 rounded-sm border border-warn-border bg-warn-soft px-1 text-center leading-[0.875rem] font-medium text-warn tabular-nums">
              {main.asks}
            </span>
          )}
        </span>
        <span className="max-w-full truncate">{mainWord}</span>
        <span className="sr-only">
          {main.asks === 0 ? null : `, ${asksWord(main.asks)}`}, {main.state}
        </span>
      </Link>
      {tabs.map((link) => {
        const current = section === link.to;
        const count = link.count ?? 0;
        const said = link.words ?? (count === 0 ? null : String(count));
        return (
          <Link
            // The page itself is `page`; a page under it (another session's chat under Sessions) is `true`, so the
            // lit tab says it holds where the user is.
            // i18n-ignore: an ARIA token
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
                <span
                  className={cn(
                    "absolute -top-1 left-[calc(50%+0.25rem)] h-4 min-w-4 rounded-sm border px-1 text-center leading-[0.875rem] tabular-nums",
                    link.alarm === 0
                      ? "border-border bg-card text-foreground"
                      : "border-destructive-border bg-destructive-soft font-medium text-destructive",
                  )}
                >
                  {count}
                </span>
              )}
            </span>
            <span className="max-w-full truncate">{link.label}</span>
            {said === null ? null : <span className="sr-only">, {said}</span>}
          </Link>
        );
      })}
      <button
        aria-expanded={openMobile}
        aria-haspopup="dialog"
        className={cn(TAB, openMobile && "text-accent-foreground")}
        data-active={openMobile || undefined}
        onClick={() => setOpenMobile(true)}
        type="button"
      >
        <span aria-hidden="true" className={tabIcon(openMobile)}>
          <MenuIcon />
          {silent ? (
            <span
              className={cn(
                "absolute right-3.5 bottom-1 size-2 rounded-full bg-warn-core ring-2",
                openMobile ? "ring-accent" : "ring-sidebar",
              )}
            />
          ) : null}
        </span>
        <span className="max-w-full truncate">{shellText("more")}</span>
        {silent ? <span className="sr-only">{shellText("notAnsweringShort")}</span> : null}
      </button>
    </nav>
  );
}

/**
 * Every signed-in page: a rail headed on the header line by the brand zone (the brand mark, the workspace's name with
 * the product's under it, the rail's fold control), then its home (the chat with the main session, its state on the icon), then
 * the workspace's tickets (with the count running and the sessions needing attention), its inbox (with the count of
 * new todos waiting on the user), the processes running and queued on this Mac (with their count), the standing roles and
 * jobs (with the count at work) and the schedules, each keeping `project`, then Settings,
 * which is the settings page, as `⌘,` and overlordd's menu go to it. The frame is a
 * column: the not-answering banner while overlordd is silent and the main-offline banner while the main session's
 * process is gone, across the whole window; then the rail beside the page, or, for a project overlordd records no
 * workspace for, the empty state in its place; then the footer strip (`StatusStrip`: overlordd's state, version and
 * menu, the usage, the open session's context, the processes). No top bar: the rail's head and its home stand in for it,
 * the tab's title names the workspace (`routes/__root.tsx`), and every page heads itself. A phone has no strip: the tab bar (`TabBar`) closes the page from
 * below, and the strip's parts sit at the foot of the rail's sheet.
 * `setup`: the page is the setup funnel, drawn for a project with no workspace too.
 */
export function Shell({
  project,
  children,
  setup,
}: {
  readonly project: string;
  readonly children: ReactNode;
  readonly setup: boolean;
}) {
  const { links, main, mainWord, sessionsRead, view, vocab, workspace, workspaces } =
    useShell(project);
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const openSettings = useOpenSettings(project);
  /** Whether the page lays the cats' floor itself (the chat, on its composer): the shell's strip stands down. */
  const [catFloor, setCatFloor] = useState(false);
  // The main session, its state and the workspace's words, from the snapshot every page reads under the
  // same key. No poll: the change stream re-reads it, the todos and the sessions when overlordd says they changed, and
  // its state drives the not-answering banner and the footer's dot.
  const stream = useChangeStream(project);
  useFollowPanelLanguage(project);
  // A stream that comes back after a drop may be a restarted overlordd on a new build: ask for it at once.
  const dropped = useRef(false);
  useEffect(() => {
    if (stream.lostSince !== null) {
      dropped.current = true;
    } else if (dropped.current) {
      dropped.current = false;
      checkForNewBuild();
    }
  }, [stream.lostSince]);
  const now = useNowEvery(AGE_STEP_MS);
  // The home is current on `/` and on the main session's own chat, never on another session's.
  const chatSession = chatSessionOf(pathname);
  // The strip is shell-wide, a context is one session's: the session whose chat is open, else the main one's.
  const meterSession = chatSession ?? main.name;
  const phone = useIsMobile();
  const onHome = pathname === "/" || (chatSession !== null && chatSession === main.name);
  // Another session's chat sits under Sessions: the rail marks Sessions and names the session beneath it. Not before
  // the sessions are read, when the main session's own chat cannot yet be told from another's.
  const otherSession = chatSession !== null && !onHome && sessionsRead ? chatSession : null;
  const section = otherSession === null ? pathname : "/tasks";
  let page: ReactNode = children;
  if (workspaces.data === undefined && !workspaces.isError) {
    page = <RoutePending />;
  } else if (workspaces.data !== undefined && workspace === undefined && !setup) {
    page = <NoWorkspace project={project} workspaces={workspaces.data} />;
  }
  return (
    <StreamStateContext.Provider value={stream}>
      <ShellDock
        enabled={workspace !== undefined}
        main={main.name}
        project={project}
        workspace={workspace?.name ?? null}
      >
        <HeaderEdgeContext value={HEADER_EDGE}>
          <SidebarProvider
            className={`${SHELL_FRAME} pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)] md:pb-[env(safe-area-inset-bottom)]`}
          >
            <a
              className="sr-only z-chrome rounded-lg bg-card px-3 py-2 text-sm font-medium shadow-md focus:not-sr-only focus:fixed focus:top-2 focus:left-2"
              href="#page"
            >
              {shellText("skipToPage")}
            </a>
            <CloseRailOnNavigate />
            <NotifyShell project={project} />
            <NotAnswering />
            {view?.mainBound === false && view.main !== null ? (
              <MainOffline
                home={onHome}
                main={view.main}
                mainWord={mainWord}
                now={now}
                project={project}
              />
            ) : null}
            {/* The rail's container is placed against this row, so it runs between the banners and the strip. */}
            <div className="relative flex min-h-0 w-full flex-1">
              <SidebarRailPanel
                child={otherSession}
                footer={
                  phone ? (
                    <>
                      {workspace === undefined ? null : (
                        <>
                          <AgentCounts project={project} variant="sheet" />
                          <Usage project={project} variant="sheet" />
                          <ProcessCount project={project} variant="sheet" />
                        </>
                      )}
                      <Footer onSettings={openSettings} variant="sheet" />
                    </>
                  ) : undefined
                }
                links={links}
                main={main}
                mainWord={mainWord}
                onHome={onHome}
                pathname={pathname}
                project={project}
                section={section}
                vocab={vocab}
                workspace={workspace?.name ?? null}
              />
              {/* `overflow-clip`, not `hidden`: the shell's main area is never a scroller, not even for a focus or a
                scrollIntoView; only the page area under it and the pages' own panes scroll. */}
              <SidebarInset className="min-w-0 overflow-clip">
                {/* The page column (its scroller, then the cats' strip) and the right dock beside it, header line to strip. */}
                <DockFrame>
                  <div
                    className="min-h-0 flex-1 overflow-y-auto outline-none"
                    id="page"
                    style={{ padding: PAGE_MARGIN }}
                    tabIndex={-1}
                  >
                    {/* A page's bad payload loses the page, not the rail; a new route clears the error. */}
                    <ErrorBoundary key={pathname} label={shellText("pageLabel")}>
                      <CatFloorClaim value={setCatFloor}>{page}</CatFloorClaim>
                    </ErrorBoundary>
                  </div>
                  {catFloor ? null : <CatStripGate />}
                </DockFrame>
                <TabBar
                  home={onHome}
                  main={main}
                  mainWord={mainWord}
                  links={links}
                  pathname={pathname}
                  project={project}
                  section={section}
                  todosOn={view?.todosOn === true}
                />
              </SidebarInset>
            </div>
            {phone ? null : (
              <StatusStrip
                onSettings={openSettings}
                project={workspace === undefined ? null : project}
                session={meterSession}
              />
            )}
          </SidebarProvider>
        </HeaderEdgeContext>
      </ShellDock>
    </StreamStateContext.Provider>
  );
}
