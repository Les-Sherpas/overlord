/**
 * The signed-in window around a page story, as `Shell` lays it out (`ShellLayout`): the rail, the phone's tab bar, the
 * footer strip at the desk, the header edge's buttons, with fixed fixtures in place of `useShell`'s reads. A page story
 * says where it is with `parameters.shell`; the dock's provider (`withDock`) must wrap it.
 */

import { StreamStateContext } from "@overlord/api/shell/useChangeStream";
import type { MainState } from "@overlord/core/shell/mainState";
import type { RailLink } from "@overlord/core/shell/useShell";
import type { Decorator } from "@storybook/react-vite";
import { type ReactNode, useEffect } from "react";
import { fn } from "storybook/test";
import { HeaderEdgeContext } from "@/components/organisms/PageHeader";
import { NotifyLayer } from "@/features/notify/NotifyLayer";
import { Footer } from "@/features/shell/Footer";
import { MainOffline } from "@/features/shell/MainOffline";
import { NotAnswering } from "@/features/shell/NotAnswering";
import { HEADER_EDGE } from "@/features/shell/Shell";
import { ShellLayout } from "@/features/shell/ShellLayout";
import { SidebarRailPanel } from "@/features/shell/SidebarRailPanel";
import { StatusStrip } from "@/features/shell/StatusStrip";
import { TabBar } from "@/features/shell/TabBar";
import { postFailure, postNotice } from "@/lib/notify";
import { useIsMobile } from "@/lib/useIsMobile";
import { STORY_PROJECT } from "./dock";

/** The main session, idle with one ask waiting, as the chat's own status says it. */
export const STORY_MAIN: MainState = { asks: 1, name: "Lead", state: "Idle", tone: "idle" };

/** The rail's items past the home, with the counts a busy workspace shows. */
export const STORY_LINKS: readonly RailLink[] = [
  { alarm: 1, count: 3, label: "Tasks", tip: null, to: "/tasks", words: null },
  { alarm: 0, count: 2, label: "Messages", tip: null, to: "/messages", words: null },
  { alarm: 0, count: null, label: "Artifacts", tip: null, to: "/artifacts", words: null },
  { alarm: 0, count: 1, label: "Processes", tip: null, to: "/processes", words: null },
  { alarm: 0, count: 2, label: "Roles & jobs", tip: null, to: "/roles", words: null },
  { alarm: 0, count: null, label: "Schedules", tip: null, to: "/schedules", words: null },
];

/** Where the window is: what `Shell` reads off the route, and the workspace's name the rail heads with. */
export type ShellPlace = {
  /** The page's path: `/` for the home, `/sessions/<name>` for another session's chat (under Tasks). */
  readonly pathname: string;
  readonly workspace?: string;
  readonly main?: MainState;
};

/** The other session whose chat is open at `pathname`, as `Shell` names it under Tasks; null on any other page. */
function childOf({ pathname, main = STORY_MAIN }: ShellPlace): string | null {
  const session = /^\/sessions\/([^/]+)$/u.exec(pathname)?.[1] ?? null;
  return session === main.name ? null : session;
}

/** The rail at `place`, as `Shell` fills it; on a phone its sheet ends on the footer's menu. */
export function StoryRail(place: ShellPlace) {
  const { pathname, workspace = "Brisk Harbor", main = STORY_MAIN } = place;
  const child = childOf(place);
  const phone = useIsMobile();
  return (
    <SidebarRailPanel
      child={child}
      footer={phone ? <Footer onSettings={fn()} variant="sheet" /> : undefined}
      links={STORY_LINKS}
      main={main}
      mainWord="Lead"
      onHome={child === null && (pathname === "/" || pathname === `/sessions/${main.name}`)}
      pathname={pathname}
      project={STORY_PROJECT}
      section={child === null ? pathname : "/tasks"}
      vocab={{}}
      workspace={workspace}
    />
  );
}

/** The phone's tab bar at `place`. */
export function StoryTabBar(place: ShellPlace) {
  const { pathname, main = STORY_MAIN } = place;
  const child = childOf(place);
  return (
    <TabBar
      home={child === null && (pathname === "/" || pathname === `/sessions/${main.name}`)}
      links={STORY_LINKS}
      main={main}
      mainWord="Lead"
      pathname={pathname}
      project={STORY_PROJECT}
      section={child === null ? pathname : "/tasks"}
      todosOn={true}
    />
  );
}

/** The footer strip at the desk (a phone has none), metering the open session's context. */
export function StoryStrip(place: ShellPlace) {
  const phone = useIsMobile();
  return phone ? null : (
    <StatusStrip onSettings={fn()} project={STORY_PROJECT} session={childOf(place) ?? "Lead"} />
  );
}

/** The change stream's state and the header edge's buttons, as `Shell` provides them; `lostSince` silences overlordd. */
export function ShellWorld({
  lostSince = null,
  children,
}: {
  readonly lostSince?: number | null;
  readonly children: ReactNode;
}) {
  return (
    <StreamStateContext.Provider value={{ lostSince }}>
      <HeaderEdgeContext value={HEADER_EDGE}>{children}</HeaderEdgeContext>
    </StreamStateContext.Provider>
  );
}

/** What the header edge's buttons read beside the snapshot: no approval waiting. */
export const HEADER_EDGE_API = {
  "GET /api/approvals": { approvals: [] },
  "GET /api/node-approvals": { approvals: [] },
};

/** The page's header bar with the shell's edge buttons (Questions, Blockers, Pins, the dock's), and nothing else of it. */
export const withHeaderEdge: Decorator = (Story) => (
  <ShellWorld>
    <Story />
  </ShellWorld>
);

/** Posts what would pop up: a decision from a session and a failure the owner caused. */
function Notices() {
  useEffect(() => {
    postNotice({
      action: { label: "Open", run: () => undefined },
      area: "Ask",
      cause: "agent",
      kind: "decision",
      session: "Ann",
      title: "Ship it?",
    });
    postFailure("Couldn't send", "The network dropped the request.", { area: "Chat" });
  }, []);
  return null;
}

/** `parameters.shell`: where the page is, and `alarms` for everything that can call for the owner at once. */
type ShellParameters = ShellPlace & { readonly alarms?: boolean };

/**
 * The story as the page of the signed-in window (`parameters.shell`, the home by default). `alarms` adds the
 * not-answering and main-offline banners and two pop-ups.
 */
export const withShell: Decorator = (Story, { parameters }) => {
  const { alarms = false, ...place }: ShellParameters = { pathname: "/", ...parameters.shell };
  return (
    <ShellWorld lostSince={alarms ? Date.now() - 10 * 60_000 : null}>
      {alarms ? (
        <>
          <NotifyLayer />
          <Notices />
        </>
      ) : null}
      <ShellLayout
        banners={
          alarms ? (
            <>
              <NotAnswering />
              <MainOffline
                home={childOf(place) === null}
                main="Lead"
                mainWord="Lead"
                now={Date.now()}
                project={STORY_PROJECT}
              />
            </>
          ) : null
        }
        rail={<StoryRail {...place} />}
        strip={<StoryStrip {...place} />}
        tabBar={<StoryTabBar {...place} />}
      >
        <Story />
      </ShellLayout>
    </ShellWorld>
  );
};
