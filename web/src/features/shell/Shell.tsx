import { StreamStateContext, useChangeStream } from "@overlord/api/shell/useChangeStream";
import { chatSessionOf } from "@overlord/core/links";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { useShell } from "@overlord/core/shell/useShell";
import { useRouterState } from "@tanstack/react-router";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { ErrorBoundary } from "@/components/organisms/ErrorBoundary";
import { HeaderEdgeContext } from "@/components/organisms/PageHeader";
import { RoutePending } from "@/components/organisms/RouteError";
import { useSidebar } from "@/components/organisms/Sidebar";
import { AgentationMount } from "@/features/agentation/AgentationMount";
import { AgentCounts } from "@/features/agentCounts/AgentCounts";
import { BlockersButton } from "@/features/blockers/BlockersButton";
import { CatFloorClaim, CatStripGate } from "@/features/cats/CatStripGate";
import { DockToggle } from "@/features/dock/DockToggle";
import { ShellDock } from "@/features/dock/ShellDock";
import { NotifyBell } from "@/features/notify/Bell";
import { NotifyShell } from "@/features/notify/NotifyShell";
import { MessagePinsButton } from "@/features/pins/MessagePinsButton";
import { PinnedLens } from "@/features/pins/PinnedLens";
import { ProcessCount } from "@/features/processes/ProcessCount";
import { QuestionsButton } from "@/features/questions/QuestionsButton";
import { Usage } from "@/features/usage/Usage";
import { useIsMobile } from "@/lib/useIsMobile";
import { checkForNewBuild } from "@/pwa";
import { Footer } from "./Footer";
import { MainOffline } from "./MainOffline";
import { NotAnswering } from "./NotAnswering";
import { NoWorkspace } from "./NoWorkspace";
import { ShellLayout } from "./ShellLayout";
import { SidebarRailPanel } from "./SidebarRailPanel";
import { StatusStrip } from "./StatusStrip";
import { useOpenSettings } from "./settingsUrl";
import { TabBar } from "./TabBar";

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

/** What every page header draws at its outer edge: the notifications' bell on a phone, the Questions and Blockers buttons and the dock's button. */
export const HEADER_EDGE = {
  bell: <NotifyBell variant="header" />,
  blockers: <BlockersButton />,
  dockToggle: <DockToggle />,
  messagePins: (
    <MessagePinsButton renderLens={(id, project) => <PinnedLens id={id} project={project} />} />
  ),
  questions: <QuestionsButton />,
};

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
      {workspace === undefined ? null : <AgentationMount project={project} />}
      <ShellDock
        enabled={workspace !== undefined}
        main={main.name}
        project={project}
        workspace={workspace?.name ?? null}
      >
        <HeaderEdgeContext value={HEADER_EDGE}>
          <ShellLayout
            banners={
              <>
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
              </>
            }
            pageFoot={catFloor ? null : <CatStripGate />}
            rail={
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
            }
            strip={
              phone ? null : (
                <StatusStrip
                  onSettings={openSettings}
                  project={workspace === undefined ? null : project}
                  session={meterSession}
                />
              )
            }
            tabBar={
              <TabBar
                home={onHome}
                links={links}
                main={main}
                mainWord={mainWord}
                pathname={pathname}
                project={project}
                section={section}
                todosOn={view?.todosOn === true}
              />
            }
          >
            {/* A page's bad payload loses the page, not the rail; a new route clears the error. */}
            <ErrorBoundary key={pathname} label="page">
              <CatFloorClaim value={setCatFloor}>{page}</CatFloorClaim>
            </ErrorBoundary>
          </ShellLayout>
        </HeaderEdgeContext>
      </ShellDock>
    </StreamStateContext.Provider>
  );
}
