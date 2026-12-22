import { configureApi } from "@overlord/api/client";
import type { Permission } from "@overlord/api/client/types.gen";
import type { PluginsView } from "@overlord/api/plugins/query";
import { pluginsQuery } from "@overlord/api/plugins/query";
import { publishStreamHeard } from "@overlord/api/shell/topicBus";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import {
  pluginRoutes,
  REFERENCE_SRC,
  REFERENCE_VIEW,
  REVIEW_VIEW,
} from "@overlord/api/testing/plugins";
import { type ScreenEntry, screenRegistry } from "@overlord/core/plugins/registry";
import { followSession } from "@overlord/core/plugins/sessionRelay";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
  useRouterState,
} from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { READY_MS } from "@/components/atoms/SandboxFrame";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { webPlatform } from "@/platform";
import { PluginFrame } from "./PluginFrame";

vi.mock("@overlord/core/plugins/sessionRelay", () => ({ followSession: vi.fn() }));

const TOKEN = "tok-reference";

const withPermissions = (permissions: Permission[]): PluginsView => ({
  ...REFERENCE_VIEW,
  plugins: REFERENCE_VIEW.plugins.map((plugin) => ({ ...plugin, permissions })),
});

function Status({ entry }: { readonly entry: ScreenEntry }) {
  const dock = useDock();
  return (
    <>
      <output data-testid="status">
        {JSON.stringify(dock.state.screenStatus[entry.key] ?? null)}
      </output>
      <output data-testid="opened">{`${dock.state.active} ${dock.state.artifact ?? ""}`}</output>
      <output data-testid="location">{useRouterState({ select: (s) => s.location.href })}</output>
    </>
  );
}

const cited = vi.fn();

/** Stands for the main session's chat on screen: its composer's cite is the spy. */
function Chat({ session }: { readonly session: string }) {
  const { registerCiteChannel } = useDock();
  useEffect(
    () => registerCiteChannel(session, { cite: cited, queued: new Set() }),
    [registerCiteChannel, session],
  );
  return null;
}

async function renderFrame(
  view: PluginsView = REFERENCE_VIEW,
  main: string | null = null,
): Promise<QueryClient> {
  const entry = screenRegistry(view, []).resident[0];
  if (entry === undefined) {
    throw new Error("the view has a resident screen");
  }
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const root = createRootRoute({
    component: () => (
      <DockProvider main={main} project="/test/workspace" workspace="overlord">
        <Status entry={entry} />
        {main === null ? null : <Chat session={main} />}
        <PluginFrame screen={entry} />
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

const frameEl = async () => (await screen.findByTitle("Reference")) as HTMLIFrameElement;

function fromFrame(frame: HTMLIFrameElement, data: unknown, source: unknown = frame.contentWindow) {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: source });
  act(() => {
    window.dispatchEvent(event);
  });
}

const action = (id: number, body: unknown) => ({
  action: body,
  id,
  kind: "action",
  token: TOKEN,
  v: 1,
});
const posts = (calls: readonly Call[]) => calls.filter((call) => call.method === "POST");

afterEach(() => {
  cited.mockReset();
  vi.useRealTimers();
});
beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});

describe("PluginFrame", () => {
  it("opens the screen's frame with scripts and forms only, and covers it until the screen is ready", async () => {
    const calls = serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts allow-forms");
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(posts(calls)).toMatchObject([
      { body: { screen: "hello" }, path: "/api/plugins/reference%40overlord/frame" },
    ]);
    fireEvent.load(frame);
    expect(screen.getByRole("status", { name: "Opening Reference" })).toBeTruthy();
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    expect(screen.queryByRole("status", { name: "Opening Reference" })).toBeNull();
  });

  it("answers ready with init: the host, the plugin, the workspace's name, the grants and the theme", async () => {
    serve(pluginRoutes());
    const queryClient = await renderFrame();
    const frame = await frameEl();
    await act(async () => {
      await queryClient.ensureQueryData(pluginsQuery("/test/workspace"));
    });
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    expect(sent).toHaveBeenCalledWith(
      expect.objectContaining({
        grants: [],
        host: { contract: { major: 1, minor: 11 }, overlord_version: "10.1.0" },
        kind: "init",
        plugin: {
          id: "reference@overlord",
          screen: "hello",
          version: "1.0.0",
          workspace: { name: "overlord" },
        },
        theme: expect.objectContaining({ scheme: "light", text_scale: 1 }),
        v: 1,
      }),
      "*",
    );
  });

  it("posts the shown frame the theme `<html>` draws after a live scheme switch, with no re-render", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    const root = document.documentElement;
    try {
      // What next-themes and the colour theme do on a switch: the class, then the colours inline, outside React.
      root.classList.add("dark");
      root.style.setProperty("--background", "#0a0b0c");
      await waitFor(() =>
        expect(sent).toHaveBeenLastCalledWith(
          expect.objectContaining({
            kind: "theme",
            theme: expect.objectContaining({
              colours: expect.objectContaining({ background: "#0a0b0c" }),
              scheme: "dark",
            }),
          }),
          "*",
        ),
      );
      root.classList.remove("dark");
      await waitFor(() =>
        expect(sent).toHaveBeenLastCalledWith(
          expect.objectContaining({
            kind: "theme",
            theme: expect.objectContaining({ scheme: "light" }),
          }),
          "*",
        ),
      );
    } finally {
      root.classList.remove("dark");
      root.style.removeProperty("--background");
    }
  });

  it("keeps the badge and sub-title a screen sets, and answers each action with its id", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(5, { a: "setBadge", count: 3, label: "reference notes" }));
    fromFrame(frame, action(6, { a: "setSubtitle", text: "  Today " }));
    expect(sent).toHaveBeenCalledWith({ id: 5, kind: "result", ok: true, v: 1, value: null }, "*");
    expect(sent).toHaveBeenCalledWith({ id: 6, kind: "result", ok: true, v: 1, value: null }, "*");
    expect(JSON.parse(screen.getByTestId("status").textContent ?? "")).toEqual({
      badge: { count: 3, label: "reference notes" },
      subtitle: "Today",
    });
    fromFrame(frame, action(7, { a: "setBadge", count: null, label: "" }));
    expect(JSON.parse(screen.getByTestId("status").textContent ?? "").badge).toBeNull();
  });

  it("ignores a message from another window and one with another frame's token", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(1, { a: "setBadge", count: 9, label: "x" }), window);
    fromFrame(frame, { ...action(2, { a: "setBadge", count: 9, label: "x" }), token: "other" });
    expect(sent).not.toHaveBeenCalled();
    expect(screen.getByTestId("status").textContent).toBe("null");
    expect(screen.queryByText("Reference didn't start")).toBeNull();
  });

  it("says the screen didn't start when a loaded page never says ready, and Reload asks for a new frame", async () => {
    const calls = serve(pluginRoutes());
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
    await renderFrame();
    fireEvent.load(await frameEl());
    await vi.advanceTimersByTimeAsync(READY_MS);
    expect(await screen.findByText("Reference didn't start")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(/did not say it was ready within 8 seconds/u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Reload" }));
    expect(await frameEl()).toBeTruthy();
    expect(screen.queryByText("Reference didn't start")).toBeNull();
    expect(posts(calls)).toHaveLength(2);
  });

  it("does not time out a page that said ready", async () => {
    serve(pluginRoutes());
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
    await renderFrame();
    const frame = await frameEl();
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    fireEvent.load(frame);
    await vi.advanceTimersByTimeAsync(READY_MS);
    expect(screen.queryByText("Reference didn't start")).toBeNull();
  });

  it("fails the screen on a message of its own that breaks the contract", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    fromFrame(frame, action(1, { a: "setBadge", count: "many", label: 1 }));
    expect(await screen.findByText("Reference didn't start")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(/not part of contract 1: action\.count: "many"/u)).toBeTruthy();
  });

  it("fails the screen when overlordd refuses to open it", async () => {
    serve({
      ...pluginRoutes(),
      "POST /api/plugins/:id/frame": () =>
        Response.json({ error: "plugin is not loaded" }, { status: 409 }),
    });
    await renderFrame();
    expect(await screen.findByText("Reference didn't start")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Details" }));
    expect(screen.getByText(/The host could not open the screen/u)).toBeTruthy();
  });

  it("plays Escape back on the frame's element, so the dock hears it", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const heard = vi.fn();
    frame.addEventListener("keydown", heard);
    fromFrame(frame, {
      key: {
        altKey: false,
        code: "Escape",
        ctrlKey: false,
        key: "Escape",
        metaKey: false,
        shiftKey: false,
      },
      kind: "key",
      token: TOKEN,
      v: 1,
    });
    expect(heard).toHaveBeenCalledOnce();
    const [event] = heard.mock.calls[0] as [KeyboardEvent];
    expect(event.key).toBe("Escape");
  });

  it("answers ready with the kinds it was granted and those permissions in full", async () => {
    const permissions: Permission[] = [
      { kind: "sessions.read" },
      { kind: "links", origins: ["https://github.com"] },
    ];
    serve(pluginRoutes(withPermissions(permissions)));
    const queryClient = await renderFrame(withPermissions(permissions));
    const frame = await frameEl();
    await act(async () => {
      await queryClient.ensureQueryData(pluginsQuery("/test/workspace"));
    });
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    expect(sent).toHaveBeenCalledWith(
      expect.objectContaining({ grants: ["sessions.read", "links"], kind: "init", permissions }),
      "*",
    );
  });

  it("does not open a frame while the plugin needs review, and Review opens the consent dialog", async () => {
    const calls = serve(pluginRoutes(REVIEW_VIEW));
    const queryClient = await renderFrame(REVIEW_VIEW);
    await act(async () => {
      await queryClient.ensureQueryData(pluginsQuery("/test/workspace"));
    });
    expect(screen.getByText("Needs your review")).toBeTruthy();
    expect(screen.queryByTitle("Reference")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Review" }));
    expect(await screen.findByRole("dialog", { name: "Allow reference?" })).toBeTruthy();
    expect(posts(calls).filter((call) => call.path.endsWith("/frame"))).toEqual([]);
  });

  it("opens the frame once the review is allowed", async () => {
    let view: PluginsView = REVIEW_VIEW;
    const calls = serve({
      ...pluginRoutes(REVIEW_VIEW),
      "GET /api/plugins": () => view,
      "POST /api/plugins/:id/allow": () => {
        view = REFERENCE_VIEW;
        return REFERENCE_VIEW.plugins[0];
      },
    });
    const queryClient = await renderFrame(REVIEW_VIEW);
    await act(async () => {
      await queryClient.ensureQueryData(pluginsQuery("/test/workspace"));
    });
    await userEvent.click(screen.getByRole("button", { name: "Review" }));
    await userEvent.click(await screen.findByRole("button", { name: "Allow" }));
    await vi.waitFor(() => expect(calls.some((call) => call.path.endsWith("/allow"))).toBe(true));
  });

  it("answers a call whose permission was not granted with permission_denied and no request", async () => {
    const calls = serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, { id: 4, kind: "call", op: "sessions.list", params: {}, token: TOKEN, v: 1 });
    expect(sent).toHaveBeenCalledWith(
      {
        error: { code: "permission_denied", message: expect.stringContaining("sessions.read") },
        id: 4,
        kind: "result",
        ok: false,
        v: 1,
      },
      "*",
    );
    expect(calls.filter((call) => call.path.startsWith("/api/plugin/v1"))).toEqual([]);
  });

  it("runs a granted call under the plugin's id for the workspace and posts its value", async () => {
    const sessions = [{ name: "overlord-main" }];
    const calls = serve({
      ...pluginRoutes(withPermissions([{ kind: "sessions.read" }])),
      "GET /api/plugin/v1/sessions": () => sessions,
      "GET /api/plugin/v1/workspace": () => ({
        key: "/test/workspace",
        main_session: "m",
        name: "overlord",
      }),
    });
    await renderFrame(withPermissions([{ kind: "sessions.read" }]));
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, { id: 1, kind: "call", op: "workspace.get", params: {}, token: TOKEN, v: 1 });
    await vi.waitFor(() =>
      expect(sent).toHaveBeenCalledWith(
        {
          id: 1,
          kind: "result",
          ok: true,
          v: 1,
          value: { key: "/test/workspace", main_session: "m", name: "overlord" },
        },
        "*",
      ),
    );
    expect(calls.at(-1)).toMatchObject({
      path: "/api/plugin/v1/workspace",
      query: { project: "/test/workspace" },
    });
  });

  it("says invalid_params for a granted call whose params do not fit, without a request", async () => {
    const calls = serve(pluginRoutes(withPermissions([{ kind: "pins.write" }])));
    await renderFrame(withPermissions([{ kind: "pins.write" }]));
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, { id: 3, kind: "call", op: "pins.done", params: {}, token: TOKEN, v: 1 });
    await vi.waitFor(() =>
      expect(sent).toHaveBeenCalledWith(
        expect.objectContaining({
          error: expect.objectContaining({ code: "invalid_params" }),
          id: 3,
        }),
        "*",
      ),
    );
    expect(calls.filter((call) => call.path.startsWith("/api/plugin/v1"))).toEqual([]);
  });

  it("opens a page of a granted links origin in a new tab without an opener, and refuses any other", async () => {
    const permissions: Permission[] = [{ kind: "links", origins: ["https://github.com"] }];
    serve(pluginRoutes(withPermissions(permissions)));
    const open = vi.spyOn(window, "open").mockReturnValue(null);
    await renderFrame(withPermissions(permissions));
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(8, { a: "openUrl", url: "https://github.com/Les-Sherpas" }));
    expect(open).toHaveBeenCalledExactlyOnceWith(
      "https://github.com/Les-Sherpas",
      "_blank",
      "noopener,noreferrer",
    );
    expect(sent).toHaveBeenCalledWith({ id: 8, kind: "result", ok: true, v: 1, value: null }, "*");
    fromFrame(frame, action(9, { a: "openUrl", url: "https://evil.example/" }));
    expect(open).toHaveBeenCalledOnce();
    expect(sent).toHaveBeenCalledWith(
      expect.objectContaining({
        error: expect.objectContaining({ code: "permission_denied" }),
        id: 9,
        ok: false,
      }),
      "*",
    );
    open.mockRestore();
  });

  it("opens an artifact in the Artifacts tab for a screen allowed artifacts.read", async () => {
    serve(pluginRoutes(withPermissions([{ kind: "artifacts.read" }])));
    await renderFrame(withPermissions([{ kind: "artifacts.read" }]));
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(10, { a: "openArtifact", id: "art-k3j9x2qd" }));
    expect(screen.getByTestId("opened").textContent).toBe("artifacts art-k3j9x2qd");
    expect(sent).toHaveBeenCalledWith({ id: 10, kind: "result", ok: true, v: 1, value: null }, "*");
  });

  it("puts a cited row in the main session's composer queue under its plugin/screen#ref handle, for a screen allowed chat.cite", async () => {
    serve(pluginRoutes(withPermissions([{ kind: "chat.cite" }])));
    await renderFrame(withPermissions([{ kind: "chat.cite" }]), "Lead");
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(
      frame,
      action(12, {
        a: "cite",
        facts: ["unlocks billing"],
        ref: "deploy-2",
        title: "Ship the API",
      }),
    );
    expect(sent).toHaveBeenCalledWith({ id: 12, kind: "result", ok: true, v: 1, value: null }, "*");
    expect(cited).toHaveBeenCalledExactlyOnceWith(
      {
        excerpt: "Ship the API\nunlocks billing",
        source: { kind: "item", ref: "reference@overlord/hello#deploy-2", what: "row" },
      },
      "item:reference@overlord/hello#deploy-2",
    );
  });

  it("refuses cite to a screen not allowed chat.cite, and with no main session says unavailable, citing nothing", async () => {
    serve(pluginRoutes());
    await renderFrame(REFERENCE_VIEW, "Lead");
    let frame = await frameEl();
    fireEvent.load(frame);
    let sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(13, { a: "cite", facts: [], ref: "r", title: "Row" }));
    expect(sent).toHaveBeenCalledWith(
      {
        error: { code: "permission_denied", message: expect.stringContaining("chat.cite") },
        id: 13,
        kind: "result",
        ok: false,
        v: 1,
      },
      "*",
    );
    expect(cited).not.toHaveBeenCalled();
    cleanup();
    serve(pluginRoutes(withPermissions([{ kind: "chat.cite" }])));
    await renderFrame(withPermissions([{ kind: "chat.cite" }]));
    frame = await frameEl();
    fireEvent.load(frame);
    sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(14, { a: "cite", facts: [], ref: "r", title: "Row" }));
    expect(sent).toHaveBeenCalledWith(
      {
        error: { code: "unavailable", message: expect.stringContaining("no chat") },
        id: 14,
        kind: "result",
        ok: false,
        v: 1,
      },
      "*",
    );
  });

  it("opens Settings → Integrations at the plugin's own settings for any screen, with no permission", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(15, { a: "openSettings" }));
    expect(sent).toHaveBeenCalledWith({ id: 15, kind: "result", ok: true, v: 1, value: null }, "*");
    await waitFor(() => {
      const url = new URL(screen.getByTestId("location").textContent ?? "", "http://host");
      expect(url.pathname).toBe("/settings");
      expect(Object.fromEntries(url.searchParams)).toEqual({
        project: "/test/workspace",
        section: "integrations",
      });
      expect(decodeURIComponent(url.hash)).toBe("#plugin-settings-reference@overlord");
    });
  });

  it("refuses openArtifact to a screen not allowed artifacts.read, and leaves the dock as it was", async () => {
    serve(pluginRoutes());
    await renderFrame();
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, action(11, { a: "openArtifact", id: "art-k3j9x2qd" }));
    expect(screen.getByTestId("opened").textContent).not.toContain("art-k3j9x2qd");
    expect(sent).toHaveBeenCalledWith(
      {
        error: { code: "permission_denied", message: expect.stringContaining("artifacts.read") },
        id: 11,
        kind: "result",
        ok: false,
        v: 1,
      },
      "*",
    );
  });

  it("refuses a files.read of a path no declaration covers with no request, and reads a declared one", async () => {
    const permissions: Permission[] = [{ kind: "files.read", paths: ["~/.lavish-axi/state.json"] }];
    const calls = serve({
      ...pluginRoutes(withPermissions(permissions)),
      "GET /api/plugin/v1/files": () => ({
        bytes: 2,
        modified_ts: 1,
        path: "/home/ann/.lavish-axi/state.json",
        text: "{}",
      }),
    });
    await renderFrame(withPermissions(permissions));
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    const read = (id: number, path: string) =>
      fromFrame(frame, {
        id,
        kind: "call",
        op: "files.read",
        params: { path },
        token: TOKEN,
        v: 1,
      });
    read(12, "~/.ssh/id_ed25519");
    expect(sent).toHaveBeenCalledWith(
      expect.objectContaining({
        error: expect.objectContaining({ code: "permission_denied" }),
        id: 12,
      }),
      "*",
    );
    expect(calls.filter((call) => call.path.startsWith("/api/plugin/v1"))).toEqual([]);
    read(13, "~/.lavish-axi/state.json");
    await vi.waitFor(() =>
      expect(sent).toHaveBeenCalledWith(
        expect.objectContaining({
          id: 13,
          ok: true,
          value: expect.objectContaining({ text: "{}" }),
        }),
        "*",
      ),
    );
    expect(calls.at(-1)).toMatchObject({
      path: "/api/plugin/v1/files",
      query: { path: "~/.lavish-axi/state.json", project: "/test/workspace" },
    });
  });

  it("relays the stream's topics a frame subscribed to and no other, and refuses a subscription its grants do not open", async () => {
    const permissions: Permission[] = [{ kind: "sessions.read" }];
    serve(pluginRoutes(withPermissions(permissions)));
    await renderFrame(withPermissions(permissions));
    const frame = await frameEl();
    fireEvent.load(frame);
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    const subscribe = (id: number, topics: string[]) =>
      fromFrame(frame, { id, kind: "subscribe", token: TOKEN, topics, v: 1 });
    subscribe(1, ["sessions", "artifacts"]);
    expect(sent).toHaveBeenCalledWith(
      expect.objectContaining({
        error: expect.objectContaining({
          code: "permission_denied",
          message: expect.stringContaining("artifacts"),
        }),
        id: 1,
        ok: false,
      }),
      "*",
    );
    act(() => publishStreamHeard({ kind: "topics", topics: ["sessions", "artifacts"] }));
    expect(sent).not.toHaveBeenCalledWith(expect.objectContaining({ kind: "changed" }), "*");

    subscribe(2, ["sessions", "plugin"]);
    expect(sent).toHaveBeenCalledWith({ id: 2, kind: "result", ok: true, v: 1, value: null }, "*");
    act(() =>
      publishStreamHeard({
        kind: "topics",
        topics: [
          "artifacts",
          "snapshot",
          "sessions",
          "plugin:reference@overlord",
          "plugin:other@m",
        ],
      }),
    );
    expect(sent).toHaveBeenCalledWith(
      { kind: "changed", topics: ["sessions", "plugin"], v: 1 },
      "*",
    );
    sent.mockClear();
    act(() => publishStreamHeard({ kind: "topics", topics: ["usage", "todos"] }));
    expect(sent).not.toHaveBeenCalled();
    act(() => publishStreamHeard({ kind: "resync" }));
    expect(sent).toHaveBeenCalledWith(
      { kind: "changed", topics: ["sessions", "plugin"], v: 1 },
      "*",
    );
  });
});

describe("PluginFrame following a session", () => {
  const MAIN_ONLY: Permission[] = [{ kind: "transcript.read", sessions: "main" }];
  const follow = (id: number, session: string, after = "c1", token = TOKEN) => ({
    after,
    id,
    kind: "follow",
    session,
    token,
    v: 1,
  });

  it("joins the main session after the screen's cursor, answers ok, and posts each event it relays", async () => {
    const close = vi.fn();
    vi.mocked(followSession).mockImplementation(() => ({ close }));
    serve(pluginRoutes(withPermissions(MAIN_ONLY)));
    await renderFrame(withPermissions(MAIN_ONLY), "Lead");
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, follow(5, "Lead"));
    expect(followSession).toHaveBeenCalledWith(
      expect.objectContaining({ after: "c1", project: "/test/workspace", session: "Lead" }),
    );
    expect(sent).toHaveBeenCalledWith({ id: 5, kind: "result", ok: true, v: 1, value: null }, "*");
    const relayed = vi.mocked(followSession).mock.calls[0]?.[0];
    relayed?.post({ live: true, type: "live" });
    expect(sent).toHaveBeenCalledWith(
      { event: { live: true, type: "live" }, kind: "session-event", session: "Lead", v: 1 },
      "*",
    );
  });

  it("replaces an earlier follow of the same session, and leaves them all when the screen goes", async () => {
    const closes = [vi.fn(), vi.fn()];
    let opened = 0;
    vi.mocked(followSession).mockImplementation(() => ({ close: closes[opened++] ?? vi.fn() }));
    serve(pluginRoutes(withPermissions(MAIN_ONLY)));
    await renderFrame(withPermissions(MAIN_ONLY), "Lead");
    const frame = await frameEl();
    fireEvent.load(frame);
    fromFrame(frame, follow(1, "Lead", "c1"));
    fromFrame(frame, follow(2, "Lead", "c2"));
    expect(closes[0]).toHaveBeenCalledTimes(1);
    expect(closes[1]).not.toHaveBeenCalled();
    fromFrame(frame, { kind: "ready", token: TOKEN, v: 1 });
    expect(closes[1]).toHaveBeenCalledTimes(1);
  });

  it("keeps the shown page's follows and subscription while a reloaded page says ready, and leaves them once it takes over", async () => {
    const close = vi.fn();
    vi.mocked(followSession).mockImplementation(() => ({ close }));
    const view = withPermissions([...MAIN_ONLY, { kind: "sessions.read" }]);
    const next = "/plugins/v/cap2/index.html?plugin_load_token=tok-next";
    let minted = 0;
    serve({
      ...pluginRoutes(view),
      "POST /api/plugins/:id/frame": () => ({ src: minted++ === 0 ? REFERENCE_SRC : next }),
    });
    const queryClient = await renderFrame(view, "Lead");
    const old = await frameEl();
    fireEvent.load(old);
    fromFrame(old, { kind: "ready", token: TOKEN, v: 1 });
    fromFrame(old, { id: 1, kind: "subscribe", token: TOKEN, topics: ["sessions"], v: 1 });
    fromFrame(old, follow(2, "Lead"));
    await act(() => queryClient.refetchQueries());
    const reloaded = await vi.waitFor(() => {
      const frame = screen
        .getAllByTitle("Reference")
        .find((one) => one.getAttribute("src")?.includes("tok-next"));
      expect(frame).toBeDefined();
      return frame as HTMLIFrameElement;
    });
    fromFrame(reloaded, { kind: "ready", token: "tok-next", v: 1 });
    expect(close).not.toHaveBeenCalled();
    const sent = vi.spyOn(old.contentWindow as Window, "postMessage");
    act(() => publishStreamHeard({ kind: "topics", topics: ["sessions"] }));
    expect(sent).toHaveBeenCalledWith({ kind: "changed", topics: ["sessions"], v: 1 }, "*");
    fireEvent.load(reloaded);
    expect(close).toHaveBeenCalledTimes(1);
  });

  it("leaves a replacement that times out, and reloads without carrying its relays over", async () => {
    const closeOriginal = vi.fn();
    const closeReplacement = vi.fn();
    const closeRetry = vi.fn();
    vi.mocked(followSession)
      .mockReturnValueOnce({ close: closeOriginal })
      .mockReturnValueOnce({ close: closeReplacement })
      .mockReturnValueOnce({ close: closeRetry });
    const view = withPermissions([...MAIN_ONLY, { kind: "sessions.read" }]);
    const replacementSrc = "/plugins/v/cap2/index.html?plugin_load_token=tok-next";
    const retrySrc = "/plugins/v/cap3/index.html?plugin_load_token=tok-retry";
    const sources = [REFERENCE_SRC, replacementSrc, retrySrc];
    let minted = 0;
    serve({
      ...pluginRoutes(view),
      "POST /api/plugins/:id/frame": () => ({ src: sources[minted++] }),
    });
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["setTimeout", "clearTimeout"] });
    const queryClient = await renderFrame(view, "Lead");
    const original = await frameEl();
    fireEvent.load(original);
    fromFrame(original, { kind: "ready", token: TOKEN, v: 1 });
    fromFrame(original, follow(1, "Lead"));

    await act(() => queryClient.refetchQueries());
    const replacement = await vi.waitFor(() => {
      const frame = screen
        .getAllByTitle<HTMLIFrameElement>("Reference")
        .find((one) => one.getAttribute("src") === replacementSrc);
      if (frame === undefined) {
        throw new Error("replacement frame is not mounted");
      }
      return frame;
    });
    const sent = vi.spyOn(replacement.contentWindow as Window, "postMessage");
    fromFrame(replacement, follow(2, "Lead", "c2", "tok-next"));
    fromFrame(replacement, {
      id: 3,
      kind: "subscribe",
      token: "tok-next",
      topics: ["sessions"],
      v: 1,
    });
    expect(closeOriginal).not.toHaveBeenCalled();

    fireEvent.load(replacement);
    expect(closeOriginal).toHaveBeenCalledOnce();
    expect(closeReplacement).not.toHaveBeenCalled();
    act(() => publishStreamHeard({ kind: "resync" }));
    expect(sent).toHaveBeenCalledWith({ kind: "changed", topics: ["sessions"], v: 1 }, "*");

    await act(() => vi.advanceTimersByTimeAsync(READY_MS));
    expect(screen.getByText("Reference didn't start")).toBeTruthy();
    expect(screen.queryByTitle("Reference")).toBeNull();
    expect(closeReplacement).toHaveBeenCalledOnce();

    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    const retry = await frameEl();
    expect(retry.getAttribute("src")).toBe(retrySrc);
    fireEvent.load(retry);
    fromFrame(retry, { kind: "ready", token: "tok-retry", v: 1 });
    const retried = vi.spyOn(retry.contentWindow as Window, "postMessage");
    act(() => publishStreamHeard({ kind: "resync" }));
    expect(retried).not.toHaveBeenCalled();
    fromFrame(retry, follow(4, "Lead", "c3", "tok-retry"));
    expect(retried).toHaveBeenCalledWith(
      { id: 4, kind: "result", ok: true, v: 1, value: null },
      "*",
    );
    expect(closeRetry).not.toHaveBeenCalled();

    cleanup();
    expect(closeOriginal).toHaveBeenCalledOnce();
    expect(closeReplacement).toHaveBeenCalledOnce();
    expect(closeRetry).toHaveBeenCalledOnce();
  });

  it("refuses to follow, or to read, a session the permission does not cover, with no stream and no request", async () => {
    const calls = serve(pluginRoutes(withPermissions(MAIN_ONLY)));
    await renderFrame(withPermissions(MAIN_ONLY), "Lead");
    const frame = await frameEl();
    fireEvent.load(frame);
    const sent = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fromFrame(frame, follow(6, "Ann"));
    expect(sent).toHaveBeenCalledWith(
      expect.objectContaining({
        error: expect.objectContaining({ code: "permission_denied" }),
        id: 6,
      }),
      "*",
    );
    fromFrame(frame, {
      id: 7,
      kind: "call",
      op: "sessions.transcript",
      params: { session: "Ann" },
      token: TOKEN,
      v: 1,
    });
    await vi.waitFor(() =>
      expect(sent).toHaveBeenCalledWith(
        expect.objectContaining({
          error: expect.objectContaining({ code: "permission_denied" }),
          id: 7,
        }),
        "*",
      ),
    );
    expect(followSession).not.toHaveBeenCalled();
    expect(calls.filter((call) => call.path.startsWith("/api/plugin/v1"))).toEqual([]);
  });
});
