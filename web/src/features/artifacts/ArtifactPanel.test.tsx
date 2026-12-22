import { configureApi } from "@overlord/api/client";
import { invalidateTopics } from "@overlord/api/shell/changes";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import snapshotFixture from "@overlord/api/testing/fixtures/snapshot.json";
import { revealArtifact } from "@overlord/core/artifacts/reveal";
import { ADDED_MS } from "@overlord/core/artifacts/useCiting";
import type { Citation } from "@overlord/core/chat/cite";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { type ReactNode, useEffect, useState } from "react";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { READY_MS } from "@/components/atoms/SandboxFrame";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { webPlatform } from "@/platform";
import { ArtifactPanel } from "./ArtifactPanel";

const cite = vi.fn<(c: Citation, queueKey?: string) => void>();
const navigate = vi.fn();
const focusSend = vi.fn();
const focusComposer = vi.fn();
/** What the dock's `useCiteSink` answers for Ann's chat: its `cite`, or null while that chat is not mounted. */
let sink: typeof cite | null = cite;
/** Redraws the panel once the test mounts Ann's chat (`mountChat`). */
let redraw: (() => void) | null = null;

vi.mock("@/features/dock/DockProvider", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/features/dock/DockProvider")>()),
  useCiteSink: () => {
    const [, again] = useState(0);
    useEffect(() => {
      redraw = () => again((n) => n + 1);
      return () => {
        redraw = null;
      };
    }, []);
    return sink;
  },
}));
vi.mock("@tanstack/react-router", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@tanstack/react-router")>()),
  useNavigate: () => navigate,
}));
vi.mock("@/lib/cite/composerFocus", () => ({
  focusComposer: () => focusComposer(),
  focusSend: () => focusSend(),
}));

const PROJECT = "/test/workspace";
const ID = "art-k3j9x2qd";
const SANDBOX =
  "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";

function frameOf(n: number, state = "open") {
  return {
    revision: n,
    src: `/lavish/v/c4p/artifact/k3y/index.html?artifact_load_token=tok-${n}&artifact_revision=${n}&overlord_scheme=light`,
    state,
    title: "Billing options",
  };
}

function viewOf(state = "open") {
  return {
    createdTs: 1_800_000_000,
    endedTs: state === "open" ? null : 1_800_000_100,
    file: "/w/.lavish/billing/index.html",
    files: ["/w/.lavish/billing/index.html"],
    id: ID,
    kind: "lavish",
    pr: null,
    project: null,
    session: "Ann",
    slug: "billing",
    state,
    ticketTitle: null,
    title: "Billing options",
    updatedTs: 1_800_000_000,
  };
}

let calls: Call[] = [];
let frames = 0;
/** What overlordd says of the artifact now: an end changes it, as `service::end` does. */
let current = "open";

type Routes = {
  readonly state?: string;
  /** The workspace turned the experimental Agentation panel on. */
  readonly agentation?: boolean;
  /** The nth frame request (1-based) that fails, with its status. */
  readonly failing?: { readonly from: number; readonly status: number };
};

function routes({ state = "open", failing, agentation = false }: Routes = {}) {
  frames = 0;
  current = state;
  calls = serve({
    "GET /api/snapshot": () => ({
      ...snapshotFixture,
      sections: { ...snapshotFixture.sections, agentation },
    }),
    "GET /api/artifacts": () => [viewOf(current)],
    "POST /api/artifacts/:id/end": () => {
      current = "ended";
      return viewOf("ended");
    },
    "POST /api/artifacts/:id/frame": () => {
      frames += 1;
      return failing !== undefined && frames >= failing.from
        ? Response.json(
            { error: "the artifact's file is gone: /Users/octocat/w/billing/index.html" },
            { status: failing.status },
          )
        : frameOf(frames, current);
    },
  });
}

/** The panel as the dock's tab body draws it, in the dock's provider; `around` stands in for the dock's own ancestors. */
async function renderPanel(
  around: (panel: ReactNode) => ReactNode = (panel) => panel,
): Promise<QueryClient> {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const root = createRootRoute({
    component: () => (
      <DockProvider main={null} project={PROJECT}>
        {around(<ArtifactPanel artifactId={ID} project={PROJECT} />)}
      </DockProvider>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  await router.load();
  render(
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return queryClient;
}

/** A message the frame's page posts, from its window: the panel has drawn its answer when this returns, so no render lands late on a button a test is about to click. */
function fromFrame(frame: HTMLIFrameElement, data: unknown): void {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: frame.contentWindow });
  act(() => {
    window.dispatchEvent(event);
  });
}

/** Stands in for the Brief's pin: asks the dock to open the artifact. */
function Opener() {
  const dock = useDock();
  return (
    <button onClick={() => dock.openArtifact(ID)} type="button">
      Open it
    </button>
  );
}

/** Stands in for the dock's own Full screen control, and shows its state. */
function FullScreen() {
  const dock = useDock();
  return (
    <>
      <button onClick={() => dock.openArtifact(ID)} type="button">
        Open tab
      </button>
      <button onClick={() => dock.setFull(true)} type="button">
        Go full
      </button>
      <span data-testid="full">{String(dock.state.full)}</span>
    </>
  );
}

const framesShown = () => [...document.querySelectorAll<HTMLIFrameElement>("iframe")];
const frameEl = () =>
  waitFor(() => {
    const [first] = framesShown();
    expect(first).toBeDefined();
    return first as HTMLIFrameElement;
  });

const PICKED = {
  rect: { height: 18, width: 120, x: 40, y: 200 },
  selector: "#plans",
  tag: "p",
  text: "Two months free",
};
const SOURCE = {
  file: "/w/.lavish/billing/index.html",
  id: ID,
  kind: "artifact",
  selector: "#plans",
  title: "Billing options",
};

/** The panel's page, loaded: its messages count once a page is on show. */
async function pageEl(): Promise<HTMLIFrameElement> {
  const frame = await frameEl();
  fireEvent.load(frame);
  return frame;
}

/** The page posts `data` from its current load, until the panel (which waits for the artifact's record) takes it. */
async function say(
  frame: HTMLIFrameElement,
  data: Record<string, unknown>,
  until: () => void,
): Promise<void> {
  await waitFor(() => {
    fromFrame(frame, { artifact_load_token: "tok-1", ...data });
    until();
  });
}

/** Ann's chat mounts: its composer's `cite` is now the dock's sink. */
function mountChat(): void {
  act(() => {
    sink = cite;
    redraw?.();
  });
}

beforeEach(() => {
  cite.mockReset();
  navigate.mockReset();
  focusSend.mockReset();
  focusComposer.mockReset();
  sink = cite;
});

afterEach(() => {
  vi.useRealTimers();
});

beforeAll(() => {
  // The app's client remembers each error's status, which tells a refusal from a server error.
  configureApi(webPlatform, new QueryClient());
});

describe("ArtifactPanel", () => {
  it("frames the artifact in a sandbox that never shares the app's origin", async () => {
    routes();
    await renderPanel();
    const frame = await frameEl();
    expect(frame.getAttribute("sandbox")).toBe(SANDBOX);
    expect(frame.getAttribute("sandbox")).not.toContain("allow-same-origin");
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(frame.getAttribute("src")).toBe(frameOf(1).src);
    expect(calls.find((c) => c.path === `/api/artifacts/${ID}/frame`)?.body).toEqual({
      scheme: "light",
    });
    expect(screen.getByText("Billing options")).toBeTruthy();
    expect(screen.getByText("open")).toBeTruthy();
  });

  it("never shows the artifact's id as its title while it loads", async () => {
    serve({
      "GET /api/snapshot": () => snapshotFixture,
      "GET /api/artifacts": () => new Promise(() => undefined),
      "POST /api/artifacts/:id/frame": () => new Promise(() => undefined),
    });
    await renderPanel();
    expect(screen.getByText("Opening…")).toBeTruthy();
    expect(screen.getByText("Opening the artifact…")).toBeTruthy();
    expect(screen.queryByText(ID)).toBeNull();
  });

  it("tells the page its scheme and turns lavish's own card off once loaded", async () => {
    routes();
    await renderPanel();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ scheme: "light", type: "overlord:scheme" }, "*");
    expect(post).toHaveBeenCalledWith({ enabled: false, type: "lavish:setAnnotationMode" }, "*");
    expect(post).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "lavish:restoreScroll" }),
      "*",
    );
  });

  it("takes the title the page sets, from the current load only, and drops it when the file changes", async () => {
    routes();
    const queryClient = await renderPanel();
    const frame = await frameEl();
    fireEvent.load(frame);
    fromFrame(frame, { artifact_load_token: "tok-0", title: "Stale", type: "lavish:documentMeta" });
    fromFrame(frame, {
      artifact_load_token: "tok-1",
      title: "Billing, v2",
      type: "lavish:documentMeta",
    });
    expect(await screen.findByText("Billing, v2")).toBeTruthy();
    expect(screen.queryByText("Stale")).toBeNull();
    await invalidateTopics(queryClient, PROJECT, [`artifact:${ID}`]);
    await waitFor(() => expect(screen.getByText("Billing options")).toBeTruthy());
    expect(screen.queryByText("Billing, v2")).toBeNull();
  });

  it("loads a changed file's page beside the one on show, and swaps once it has loaded", async () => {
    routes();
    const queryClient = await renderPanel();
    const first = await frameEl();
    fireEvent.load(first);
    fromFrame(first, { artifact_load_token: "tok-1", type: "lavish:scroll", x: 0, y: 340 });
    await invalidateTopics(queryClient, PROJECT, [`artifact:${ID}`]);
    await waitFor(() => expect(framesShown()).toHaveLength(2));
    const next = framesShown()[1] as HTMLIFrameElement;
    expect(next.getAttribute("src")).toBe(frameOf(2).src);
    const post = vi.spyOn(next.contentWindow as Window, "postMessage");
    fireEvent.load(next);
    expect(post).toHaveBeenCalledWith({ type: "lavish:restoreScroll", x: 0, y: 340 }, "*");
    expect(framesShown()).toEqual([next]);
  });

  it("says the viewer isn't running on a server error, and frames again on Try again", async () => {
    routes({ failing: { from: 1, status: 502 } });
    await renderPanel();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The artifact viewer isn't running.");
    expect(alert.textContent).not.toContain("/Users/octocat");
    routes();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await frameEl()).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says the page is gone, with no Try again and the path kept off the screen, when overlordd refuses", async () => {
    routes({ failing: { from: 1, status: 409 } });
    await renderPanel();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe("This artifact's page is gone.");
    await userEvent.hover(within(alert).getByText("This artifact's page is gone."));
    expect((await screen.findByRole("tooltip")).textContent).toContain("is gone: /Users/octocat");
    expect(screen.queryByRole("button", { name: "Try again" })).toBeNull();
  });

  it("hides the page it still holds when asking for a new one failed", async () => {
    routes({ failing: { from: 2, status: 502 } });
    const queryClient = await renderPanel();
    fireEvent.load(await frameEl());
    await invalidateTopics(queryClient, PROJECT, [`artifact:${ID}`]);
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(framesShown()).toHaveLength(0);
  });

  it("says the page didn't load when a loaded page never says ready", async () => {
    routes();
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
    try {
      await renderPanel();
      fireEvent.load(await frameEl());
      await vi.advanceTimersByTimeAsync(READY_MS);
      expect((await screen.findByRole("alert")).textContent).toContain("The page didn't load.");
      expect(framesShown()).toHaveLength(0);
      await userEvent.click(screen.getByRole("button", { name: "Try again" }));
      expect(await frameEl()).toBeTruthy();
      expect(screen.queryByRole("alert")).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it.each(["before", "after"])(
    "consumes readiness received %s load and waits again on the same frame's next load",
    async (timing) => {
      routes();
      vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
      await renderPanel();
      const frame = await frameEl();
      const ready = () =>
        fromFrame(frame, { artifact_load_token: "tok-1", type: "overlord:ready" });
      if (timing === "before") {
        ready();
      }
      fireEvent.load(frame);
      if (timing === "after") {
        ready();
      }
      await act(() => vi.advanceTimersByTimeAsync(READY_MS));
      expect(screen.queryByRole("alert")).toBeNull();

      fireEvent.load(frame);
      await act(() => vi.advanceTimersByTimeAsync(READY_MS));
      expect(screen.getByRole("alert").textContent).toContain("The page didn't load.");
      await userEvent.click(screen.getByRole("button", { name: "Try again" }));
      expect(await frameEl()).not.toBe(frame);
    },
  );

  it("shows an ended review read-only: its banner, no End review, the page told so but never inert, so it scrolls", async () => {
    routes({ state: "ended" });
    await renderPanel();
    expect(await screen.findByText(/This review has ended/u)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "End review" })).toBeNull();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fireEvent.load(frame);
    expect(frame.hasAttribute("inert")).toBe(false);
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:readOnly" }, "*");
  });

  it("says an archived artifact is the page as its task closed, in the workspace's word", async () => {
    routes({ state: "archived" });
    await renderPanel();
    expect(
      await screen.findByText(
        "This artifact is archived: the page as it stood when its task closed. It can't take feedback.",
      ),
    ).toBeTruthy();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fireEvent.load(frame);
    expect(frame.hasAttribute("inert")).toBe(false);
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:readOnly" }, "*");
  });

  it("leaves an open review's page live and its forms taking input", async () => {
    routes();
    await renderPanel();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fireEvent.load(frame);
    expect(frame.hasAttribute("inert")).toBe(false);
    expect(post).toHaveBeenCalledWith({ on: false, type: "overlord:readOnly" }, "*");
  });

  it("draws the dock's Full screen in its row, for the dock to act on", async () => {
    routes();
    await renderPanel();
    expect(await screen.findByRole("button", { name: "Full screen" })).toBeTruthy();
  });

  it("ends an open review on the second press, without framing it again", async () => {
    routes();
    await renderPanel();
    fireEvent.load(await frameEl());
    await userEvent.click(screen.getByRole("button", { name: "End review" }));
    expect(calls.some((c) => c.path === `/api/artifacts/${ID}/end`)).toBe(false);
    await userEvent.click(screen.getByRole("button", { name: "End review?" }));
    expect(await screen.findByText(/This review has ended/u)).toBeTruthy();
    expect(calls.filter((c) => c.path === `/api/artifacts/${ID}/end`)).toHaveLength(1);
    expect(frames).toBe(1);
    expect(screen.queryByRole("button", { name: /End review/u })).toBeNull();
    expect(screen.getByRole("region", { name: "Artifact Billing options" })).toBe(
      document.activeElement,
    );
  });

  it("takes the focus when the dock opens the artifact", async () => {
    routes();
    await renderPanel((panel) => (
      <>
        <Opener />
        {panel}
      </>
    ));
    await frameEl();
    await userEvent.click(screen.getByRole("button", { name: "Open it" }));
    await waitFor(() =>
      expect(screen.getByRole("region", { name: "Artifact Billing options" })).toBe(
        document.activeElement,
      ),
    );
  });

  it("leaves Escape to the dock", async () => {
    routes();
    const dock = vi.fn();
    await renderPanel((panel) => (
      // biome-ignore lint/a11y/noStaticElementInteractions: stands in for the dock, which listens for Escape on its element.
      <div onKeyDown={dock}>{panel}</div>
    ));
    fireEvent.keyDown(await frameEl(), { key: "Escape" });
    expect(dock).toHaveBeenCalledOnce();
  });
});

describe("citing from the page", () => {
  it("offers Cite under a selection and puts the cited part in the composer at once, no comment field", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    expect(cite).toHaveBeenCalledExactlyOnceWith({ excerpt: "Two months free", source: SOURCE });
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
  });

  it("drops the Cite button when the page drops the selection", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    fromFrame(frame, { artifact_load_token: "tok-1", type: "overlord:unselect" });
    await waitFor(() => expect(screen.queryByRole("button", { name: "Cite" })).toBeNull());
    expect(cite).not.toHaveBeenCalled();
  });

  it("offers Cite on a cited element, and keeps its Escape from the dock", async () => {
    routes();
    const dock = vi.fn();
    await renderPanel((panel) => (
      // biome-ignore lint/a11y/noStaticElementInteractions: stands in for the dock, which listens for Escape on its element.
      <div onKeyDown={dock}>{panel}</div>
    ));
    const frame = await pageEl();
    await say(
      frame,
      { ...PICKED, selector: "#plans > div:nth-of-type(2)", type: "overlord:element" },
      () => expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    screen.getByRole("button", { name: "Cite" }).focus();
    await userEvent.keyboard("{Escape}");
    expect(cite).not.toHaveBeenCalled();
    expect(dock).not.toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
    expect(screen.getByRole("region", { name: "Artifact Billing options" })).toBe(
      document.activeElement,
    );
  });

  it("offers the session's chat while none is mounted, and cites nothing meanwhile", async () => {
    routes();
    sink = null;
    await renderPanel();
    const frame = await pageEl();
    await say(
      frame,
      { ...PICKED, selector: "#plans > div:nth-of-type(2)", type: "overlord:element" },
      () => expect(screen.getByRole("button", { name: "Open Ann's chat to cite" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Open Ann's chat to cite" }));
    expect(navigate).toHaveBeenCalledWith({
      params: { name: "Ann" },
      search: true,
      to: "/sessions/$name",
    });
    expect(cite).not.toHaveBeenCalled();
  });

  it("offers the chat on the Cite button itself for a selection while none is mounted, then cites once it is", async () => {
    routes();
    sink = null;
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Open Ann's chat to cite" })).toBeTruthy(),
    );
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Open Ann's chat to cite" }));
    expect(navigate).toHaveBeenCalledOnce();
    mountChat();
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    expect(cite).toHaveBeenCalledOnce();
  });

  it("drops the page's selection with the pick, cited or cancelled", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    expect(post).toHaveBeenCalledWith({ type: "overlord:clearSelection" }, "*");
    post.mockClear();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    screen.getByRole("button", { name: "Cite" }).focus();
    await userEvent.keyboard("{Escape}");
    expect(post).toHaveBeenCalledWith({ type: "overlord:clearSelection" }, "*");
  });

  it("drops the bare Cite button on Escape, and the focus goes to the panel", async () => {
    routes();
    const dock = vi.fn();
    await renderPanel((panel) => (
      // biome-ignore lint/a11y/noStaticElementInteractions: stands in for the dock, which listens for Escape on its element.
      <div onKeyDown={dock}>{panel}</div>
    ));
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    screen.getByRole("button", { name: "Cite" }).focus();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
    expect(dock).not.toHaveBeenCalled();
    expect(screen.getByRole("region", { name: "Artifact Billing options" })).toBe(
      document.activeElement,
    );
  });

  it("closes a pick, and cites nothing, when the review ends while its Cite button is up", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:element" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    const end = screen.getByRole("button", { name: "End review" });
    await userEvent.click(end);
    await userEvent.click(screen.getByRole("button", { name: "End review?" }));
    await screen.findByText(/This review has ended/u);
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
    expect(cite).not.toHaveBeenCalled();
  });

  it("says what was cited: added to the next message, with Show only where the composer is out of sight", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:element" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    expect(screen.getByRole("status").textContent).toContain("Added to Ann's next message.");
    expect(screen.queryByRole("button", { name: "Show" })).toBeNull();
  });

  it("in Full screen, Show leaves it and puts the focus in the composer; the line goes by itself after a while", async () => {
    routes();
    await renderPanel((panel) => (
      <>
        <FullScreen />
        {panel}
      </>
    ));
    const frame = await pageEl();
    await userEvent.click(screen.getByRole("button", { name: "Open tab" }));
    await userEvent.click(screen.getByRole("button", { name: "Go full" }));
    expect(screen.getByTestId("full").textContent).toBe("true");
    await say(frame, { ...PICKED, type: "overlord:element" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Cite" }));
    await userEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(screen.getByTestId("full").textContent).toBe("false");
    await waitFor(() => expect(focusComposer).toHaveBeenCalledOnce());
    expect(screen.queryByRole("button", { name: "Show" })).toBeNull();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    act(() =>
      fromFrame(frame, {
        artifact_load_token: "tok-1",
        prompt: { prompt: "Yes" },
        type: "lavish:queuePrompt",
      }),
    );
    expect(screen.getByRole("status").textContent).toContain("Added to Ann's next message.");
    act(() => vi.advanceTimersByTime(ADDED_MS));
    expect(screen.getByRole("status").textContent).not.toContain("Added to");
  });

  it("says Cite element is on, and what to do", async () => {
    routes();
    await renderPanel();
    await pageEl();
    const toggle = await screen.findByRole("button", { name: "Cite element" });
    await waitFor(() => expect((toggle as HTMLButtonElement).disabled).toBe(false));
    await userEvent.click(toggle);
    expect(screen.getByRole("status").textContent).toContain("Click an element");
    expect(toggle.getAttribute("aria-pressed")).toBe("true");
    await userEvent.click(toggle);
    expect(screen.getByRole("status").textContent).not.toContain("Click an element");
  });

  it("offers no Annotate while the Agentation flag is off", async () => {
    routes();
    await renderPanel();
    await pageEl();
    await screen.findByRole("button", { name: "Cite element" });
    expect(screen.queryByRole("button", { name: "Annotate" })).toBeNull();
    expect((await frameEl()).getAttribute("data-artifact-id")).toBe(ID);
  });

  it("turns the page's element picker on with Annotate, and takes the pick for a comment instead of a citation", async () => {
    routes({ agentation: true });
    await renderPanel();
    const frame = await pageEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    const annotate = await screen.findByRole("button", { name: "Annotate" });
    await userEvent.click(annotate);
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    expect(screen.getByRole("button", { name: "Cite element" }).getAttribute("aria-pressed")).toBe(
      "false",
    );
    await say(frame, { ...PICKED, type: "overlord:element" }, () =>
      expect(screen.getByRole("textbox")).toBeTruthy(),
    );
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
  });

  it("exits annotation mode and discards the pending comment when the review ends", async () => {
    routes({ agentation: true });
    await renderPanel();
    const frame = await pageEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    await userEvent.click(await screen.findByRole("button", { name: "Annotate" }));
    await say(frame, { ...PICKED, type: "overlord:element" }, () =>
      expect(screen.getByRole("textbox")).toBeTruthy(),
    );
    post.mockClear();
    await userEvent.click(screen.getByRole("button", { name: "End review" }));
    await userEvent.click(screen.getByRole("button", { name: "End review?" }));
    await screen.findByText(/This review has ended/u);

    expect(screen.queryByRole("textbox")).toBeNull();
    expect(post).toHaveBeenCalledWith({ on: false, type: "overlord:citeElement" }, "*");
    fromFrame(frame, { ...PICKED, artifact_load_token: "tok-1", type: "overlord:element" });
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(cite).not.toHaveBeenCalled();
  });

  it("switches Cite element on and off in the page, again after a reload", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    await userEvent.click(screen.getByRole("button", { name: "Cite element" }));
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    post.mockClear();
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ on: true, type: "overlord:citeElement" }, "*");
    await userEvent.click(screen.getByRole("button", { name: "Cite element" }));
    expect(post).toHaveBeenLastCalledWith({ on: false, type: "overlord:citeElement" }, "*");
  });

  it("drops a Cite button a reload of the page outdated", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { ...PICKED, type: "overlord:selection" }, () =>
      expect(screen.getByRole("button", { name: "Cite" })).toBeTruthy(),
    );
    fireEvent.load(frame);
    expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
  });

  it.each(["ended", "archived"])(
    "takes nothing from an %s review: no Cite element, no pick, no form answer",
    async (state) => {
      {
        routes({ state });
        await renderPanel();
        const frame = await pageEl();
        await screen.findByText(/This (review has ended|artifact is archived)/u);
        expect(screen.queryByRole("button", { name: "Cite element" })).toBeNull();
        fromFrame(frame, { ...PICKED, artifact_load_token: "tok-1", type: "overlord:selection" });
        fromFrame(frame, { ...PICKED, artifact_load_token: "tok-1", type: "overlord:element" });
        fromFrame(frame, {
          artifact_load_token: "tok-1",
          prompt: { prompt: "Yes" },
          type: "lavish:queuePrompt",
        });
        fromFrame(frame, { artifact_load_token: "tok-1", type: "lavish:sendQueuedPrompts" });
        expect(screen.queryByRole("button", { name: "Cite" })).toBeNull();
        expect(screen.queryByRole("textbox")).toBeNull();
        expect(cite).not.toHaveBeenCalled();
        expect(focusSend).not.toHaveBeenCalled();
      }
    },
  );
});

describe("a form's answer", () => {
  it("queues as a citation: its text, its selector, its answer with the context data as the comment", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    const prompt = {
      prompt: 'Pick: Yearly\n\nContext data:\n{\n  "plan": "Yearly"\n}',
      selector: "form > button",
      tag: "button",
      text: "Queue my pick",
      uid: "u1",
    };
    await say(frame, { prompt, type: "lavish:queuePrompt" }, () => expect(cite).toHaveBeenCalled());
    expect(cite).toHaveBeenCalledWith({
      comment: prompt.prompt,
      excerpt: "Queue my pick",
      source: { ...SOURCE, selector: "form > button" },
    });
  });

  it("is queued under the page's own key, held per artifact, so a repeated answer replaces the unsent one", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    const prompt = {
      _lavishQueueKey: "plan",
      prompt: "Pick: Yearly",
      selector: "form > button",
      text: "Queue my pick",
    };
    await say(frame, { prompt, type: "lavish:queuePrompt" }, () => expect(cite).toHaveBeenCalled());
    expect(cite).toHaveBeenCalledWith(
      expect.objectContaining({ comment: "Pick: Yearly" }),
      `${ID}:plan`,
    );
  });

  it("with no selector is cited against the whole page", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { prompt: { prompt: "Yes" }, type: "lavish:queuePrompt" }, () =>
      expect(cite).toHaveBeenCalled(),
    );
    expect(cite.mock.calls[0]?.[0]).toMatchObject({ excerpt: "", source: { selector: "html" } });
  });

  it("only moves the focus to Send when the page asks for its answers to go", async () => {
    routes();
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { type: "lavish:sendQueuedPrompts" }, () =>
      expect(focusSend).toHaveBeenCalled(),
    );
    expect(cite).not.toHaveBeenCalled();
  });

  it("is held while no chat is mounted, said so with the chat to open, and handed over once it mounts", async () => {
    routes();
    sink = null;
    await renderPanel();
    const frame = await pageEl();
    const answer = (text: string) => ({
      prompt: { _lavishQueueKey: "plan", prompt: text, selector: "form" },
      type: "lavish:queuePrompt",
    });
    await say(frame, answer("Monthly"), () =>
      expect(screen.getByText(/Waiting for Ann's chat to open/u)).toBeTruthy(),
    );
    fromFrame(frame, { artifact_load_token: "tok-1", ...answer("Yearly") });
    await userEvent.click(screen.getByRole("button", { name: "Open Ann's chat" }));
    expect(navigate).toHaveBeenCalledWith({
      params: { name: "Ann" },
      search: true,
      to: "/sessions/$name",
    });
    expect(cite).not.toHaveBeenCalled();
    mountChat();
    expect(cite).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ comment: "Yearly" }),
      `${ID}:plan`,
    );
    expect(screen.queryByText(/Waiting for/u)).toBeNull();
    expect(screen.getByRole("status").textContent).toContain("Added to Ann's next message.");
  });

  it("discards a waiting answer when the review ends before the chat mounts", async () => {
    routes();
    sink = null;
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { prompt: { prompt: "Yes" }, type: "lavish:queuePrompt" }, () =>
      expect(screen.getByRole("button", { name: "Open Ann's chat" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "End review" }));
    await userEvent.click(screen.getByRole("button", { name: "End review?" }));
    await screen.findByText(/This review has ended/u);

    expect(screen.queryByRole("button", { name: "Open Ann's chat" })).toBeNull();
    mountChat();
    expect(cite).not.toHaveBeenCalled();
    expect(screen.queryByText(/Added to Ann's next message/u)).toBeNull();
  });

  it("is dropped when Discard is pressed while it waits", async () => {
    routes();
    sink = null;
    await renderPanel();
    const frame = await pageEl();
    await say(frame, { prompt: { prompt: "Yes" }, type: "lavish:queuePrompt" }, () =>
      expect(screen.getByRole("button", { name: "Discard" })).toBeTruthy(),
    );
    await userEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(screen.queryByText(/Waiting for/u)).toBeNull();
    mountChat();
    expect(cite).not.toHaveBeenCalled();
  });
});

describe("revealing a cited part", () => {
  const SELECTOR = "#plans > div:nth-of-type(2)";

  it("asks the page to show the part once it has loaded, once per request", async () => {
    routes();
    act(() => revealArtifact(ID, SELECTOR));
    await renderPanel();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    expect(post).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "lavish:revealElement" }),
      "*",
    );
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ selector: SELECTOR, type: "lavish:revealElement" }, "*");
    post.mockClear();
    fireEvent.load(frame);
    expect(post).not.toHaveBeenCalledWith(
      expect.objectContaining({ type: "lavish:revealElement" }),
      "*",
    );
    act(() => revealArtifact(ID, SELECTOR));
    expect(post).toHaveBeenCalledWith({ selector: SELECTOR, type: "lavish:revealElement" }, "*");
  });
});
