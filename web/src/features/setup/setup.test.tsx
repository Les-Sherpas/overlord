import type { WorkspaceListing } from "@overlord/api/client/types.gen";
import { zPostApiWorkspacesBody } from "@overlord/api/client/zod.gen";
import { modelsQuery } from "@overlord/api/models";
import { workspacesQuery } from "@overlord/api/shell/query";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { SetupPage } from "./SetupPage";

let workspaces: WorkspaceListing[] = [];
let ready = true;
/** Mimic as the preflight reports it. */
let mimic: "unconfigured" | "unreachable" | "refused" | "connected" = "connected";
/** `mimic.url` as the preflight reports it, if set. */
let mimicUrl: string | undefined;
/** What `GET /api/models` lists. */
let models: string[] = [];
const EFFORTS = { "mimic/claude-opus-5-5": ["steady", "deliberate"] };
/** The administrator link the host sets, if any. */
let contact: string | undefined;
let created: unknown[] = [];
/** The model sources connected through the setup, in order, with the key sent. */
let connected: string[] = [];
/** While set, a create waits for it: the test lets it answer. */
let holdCreate: Promise<void> | null = null;
let createStarted: (() => void) | null = null;
let readWorkspaces: (() => Promise<WorkspaceListing[]>) | null = null;
/** While set, a create records the workspace, then refuses with these words: it stopped partway. */
let refuseCreate: string | null = null;
/** While set, a create refuses with these words before it records anything. */
let refuseEarly: string | null = null;
/** Whether the workspaces read fails once a create was refused: what the refusal left is unknown. */
let downAfterRefusal = false;
let workspacesDown = false;
/** Whether the session host answers the preflight. */
let hostUp = true;
/** Whether the preflight itself fails to answer. */
let preflightDown = false;
/** What `GET /api/snapshot` answers. */
let snapshot: unknown = fixture;

const check = (id: string, ok: boolean, detail: string) => ({ detail, id, ok });

const NO_MODEL =
  "no model: /Users/l/.local/share/overlord/agent/models.yml configures no provider that serves one";

/** The preflight as overlordd reads it now. */
function preflight() {
  return {
    checks: [
      check("session-host", hostUp, hostUp ? "0 session homes" : "session host: no answer"),
      check("models", ready, ready ? "1 models" : NO_MODEL),
    ],
    mimic,
    ok: ready,
    ...(contact === undefined ? {} : { contact }),
    ...(mimicUrl === undefined ? {} : { mimicUrl }),
  };
}

/** overlordd as the funnel sees it: its workspaces, the host checks, and a create that adds one. */
function fakeOverlordd(): void {
  serve({
    "GET /api/models": () => ({ efforts: EFFORTS, models, no_tool_choice: [] }),
    "GET /api/setup/preflight": () =>
      preflightDown
        ? Response.json({ error: "overlordd is restarting" }, { status: 503 })
        : preflight(),
    "POST /api/setup/models/mimic": ({ body }) => {
      const { url, key } = body as { url: string; key: string };
      if (key !== "mimic-good") {
        return Response.json(
          { error: "Mimic refused that key: check it was copied whole and is still active" },
          { status: 409 },
        );
      }
      connected.push(`mimic:${url}:${key}`);
      ready = true;
      mimic = "connected";
      mimicUrl = url;
      return preflight();
    },
    "GET /api/snapshot": () => snapshot,
    "GET /api/workspaces": () =>
      workspacesDown
        ? Response.json({ error: "overlordd is restarting" }, { status: 503 })
        : (readWorkspaces?.() ?? workspaces),
    "POST /api/workspaces": async ({ body, query }) => {
      const asked = zPostApiWorkspacesBody.parse(body);
      createStarted?.();
      await holdCreate;
      if (refuseEarly !== null) {
        workspacesDown = downAfterRefusal;
        return Response.json({ error: refuseEarly }, { status: 409 });
      }
      created.push({ ...asked, project: query.project });
      workspaces = [...workspaces, { key: query.project ?? "", name: asked.name }];
      if (refuseCreate !== null) {
        return Response.json({ error: refuseCreate }, { status: 500 });
      }
      return { sessions: [], joined: [], main: "Leda", not_joined: [] };
    },
  });
}

/** Where the setup's router is now: the chat's URL once a create worked. */
let at = () => "";

/** The setup in a router of its own, as the route draws it for one project. */
function renderSetup(project: string): QueryClient {
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: createRootRoute({ component: () => <SetupPage search={{ project }} /> }),
  });
  at = () => router.state.location.href;
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <SidebarProvider>
        <RouterProvider router={router} />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  return queryClient;
}

beforeEach(() => {
  workspaces = [{ key: "/perso/workspace", name: "Castle" }];
  ready = true;
  mimic = "connected";
  mimicUrl = undefined;
  models = ["mimic/auto", "mimic/claude-opus-5-5"];
  contact = undefined;
  created = [];
  connected = [];
  holdCreate = null;
  createStarted = null;
  readWorkspaces = null;
  refuseCreate = null;
  refuseEarly = null;
  downAfterRefusal = false;
  workspacesDown = false;
  hostUp = true;
  preflightDown = false;
  snapshot = fixture;
  fakeOverlordd();
});

const GARDEN = "/perso/garden";

/** The bar's line beside Create and start. */
const summaryText = () =>
  screen
    .getAllByRole("status")
    .map((e) => e.textContent ?? "")
    .find((t) => t.startsWith("Creates ")) ?? "";

/** Resolves once the create worked and the main session's chat opened. */
const chatOpened = (project: string) =>
  waitFor(() => expect(at()).toBe(`/?project=${encodeURIComponent(project)}`));

/** The name field's value. */
const nameValue = async () => ((await screen.findByLabelText("Name")) as HTMLInputElement).value;

describe("the setup form", () => {
  it("asks for Mimic's address, prefilled with this Mac's, and its key when no model is set up", async () => {
    ready = false;
    mimic = "unconfigured";
    renderSetup(GARDEN);
    expect(await screen.findByRole("heading", { name: "Connect Mimic" })).toBeTruthy();
    expect(await screen.findByLabelText("Mimic address")).toBeTruthy();
    expect((screen.getByLabelText("Mimic address") as HTMLInputElement).value).toBe(
      "http://localhost:8787",
    );
    expect((screen.getByLabelText("Mimic key") as HTMLInputElement).type).toBe("password");
    expect(screen.queryByRole("radio")).toBeNull();
    expect(screen.queryByText(/Anthropic/u)).toBeNull();
    expect(
      screen.getByRole("button", { name: "Create and start" }).getAttribute("aria-disabled"),
    ).toBe("true");
    // Connect cannot act with no key: it says why, beside it and to a screen reader.
    const connect = screen.getByRole("button", { name: "Connect" });
    expect(connect.getAttribute("aria-disabled")).toBe("true");
    const why = document.getElementById(connect.getAttribute("aria-describedby") ?? "");
    expect(why?.textContent).toBe("Type Mimic's key to connect.");
  });

  it("says in the bar that the checks could not run when the first read fails, not that it is checking", async () => {
    preflightDown = true;
    renderSetup(GARDEN);
    // The part's alert and the bar beside Create and start say the same thing.
    await waitFor(() => expect(screen.getAllByText("The checks could not run.")).toHaveLength(2));
    const button = screen.getByRole("button", { name: "Create and start" });
    const why = document.getElementById(button.getAttribute("aria-describedby") ?? "");
    expect(why?.textContent).toBe("The checks could not run.");
    expect(screen.queryByText("Checking this Mac…")).toBeNull();
  });

  it("connects Mimic by address and key, saying why a refused key did not, then creates on mimic/auto", async () => {
    const user = userEvent.setup();
    ready = false;
    mimic = "unconfigured";
    renderSetup(GARDEN);
    const address = await screen.findByLabelText("Mimic address");
    await user.clear(address);
    await user.type(address, "https://mimic.example.com");
    const key = screen.getByLabelText("Mimic key");
    await user.type(key, "mimic-bad");
    await user.click(screen.getByRole("button", { name: "Connect" }));
    expect(
      await screen.findByText(
        "Mimic refused that key: check it was copied whole and is still active.",
      ),
    ).toBeTruthy();
    await user.clear(key);
    await user.type(key, "mimic-good");
    await user.click(screen.getByRole("button", { name: "Connect" }));
    expect(await screen.findByText(/Connected through Mimic/u)).toBeTruthy();
    expect(connected).toEqual(["mimic:https://mimic.example.com:mimic-good"]);
    expect(summaryText()).toMatch(/ on Mimic\.$/u);
    const name = await nameValue();
    await user.click(screen.getByRole("button", { name: "Create and start" }));
    await chatOpened(GARDEN);
    expect(created).toEqual([{ model: "mimic/auto", modelEffort: null, name, project: GARDEN }]);
  });

  it("holds Mimic's fields in a group inside the one page form, where Enter connects and Connect is no submit", async () => {
    const user = userEvent.setup();
    ready = false;
    mimic = "unconfigured";
    renderSetup(GARDEN);
    const key = await screen.findByLabelText("Mimic key");
    // A form inside a form is invalid, and a browser submits the page for it.
    expect(document.querySelectorAll("form form")).toHaveLength(0);
    expect(screen.getByRole("group", { name: "Mimic connection" }).contains(key)).toBe(true);
    expect(screen.getByRole("button", { name: "Connect" }).getAttribute("type")).toBe("button");
    await user.type(key, "mimic-good{Enter}");
    expect(await screen.findByText(/Connected through Mimic/u)).toBeTruthy();
    expect(connected).toHaveLength(1);
    expect(created).toEqual([]);
  });

  it("creates from Enter in the name field once nothing is left to do, and not before", async () => {
    const user = userEvent.setup();
    ready = false;
    mimic = "unconfigured";
    renderSetup(GARDEN);
    const name = await screen.findByLabelText("Name");
    await user.type(name, "{Enter}");
    expect(created).toEqual([]);
    await user.type(await screen.findByLabelText("Mimic key"), "mimic-good{Enter}");
    expect(await screen.findByText(/Connected through Mimic/u)).toBeTruthy();
    await user.type(screen.getByLabelText("Name"), "{Enter}");
    await chatOpened(GARDEN);
    expect(created).toHaveLength(1);
  });

  it("says Mimic is unreachable at its address, and that it refused its key", async () => {
    ready = false;
    mimic = "unreachable";
    mimicUrl = "http://localhost:8787";
    renderSetup(GARDEN);
    expect(await screen.findByText("Mimic unreachable at http://localhost:8787")).toBeTruthy();
    expect(screen.getByText("Start Mimic, or fix its address below, then Connect.")).toBeTruthy();
    cleanup();
    mimic = "refused";
    renderSetup(GARDEN);
    expect(await screen.findByText("Mimic refused its key")).toBeTruthy();
    expect(screen.getByText("Type its key again below, then Connect.")).toBeTruthy();
  });

  it("says Connected above the form while Mimic answers but no model is set up, and Mimic's default address when unreachable with none kept", async () => {
    ready = false;
    mimic = "connected";
    renderSetup(GARDEN);
    expect(await screen.findByRole("heading", { name: "Connect Mimic" })).toBeTruthy();
    expect(await screen.findByText("Connected")).toBeTruthy();
    cleanup();
    mimic = "unreachable";
    renderSetup(GARDEN);
    expect(await screen.findByText("Mimic unreachable at http://localhost:8787")).toBeTruthy();
    expect(screen.queryByText("Connected")).toBeNull();
  });

  it("starts on the first OMP listing without preferring Mimic or appending an effort", async () => {
    models = ["openai-codex/gpt-6.2-sol", "mimic/auto", "mimic/claude-opus-5-5"];
    renderSetup(GARDEN);
    const name = await nameValue();
    await userEvent.setup().click(screen.getByRole("button", { name: "Create and start" }));
    await chatOpened(GARDEN);
    expect(created).toEqual([
      { model: "openai-codex/gpt-6.2-sol", modelEffort: null, name, project: GARDEN },
    ]);
  });

  it("excludes stale Mimic options and creates on native OMP when Mimic refuses its key", async () => {
    const user = userEvent.setup();
    mimic = "refused";
    models = ["mimic/auto", "openai-codex/gpt-6.2-sol", "openai-codex/gpt-6.2"];
    renderSetup(GARDEN);
    await screen.findByRole("heading", { name: "Choose a model" });
    expect(screen.queryByLabelText("Mimic key")).toBeNull();
    const model = await screen.findByRole("combobox", { name: "Model" });
    await user.tripleClick(model);
    await user.keyboard("mimic");
    expect(screen.queryByRole("option", { name: /mimic/iu })).toBeNull();
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("button", { name: "Create and start" }));
    await chatOpened(GARDEN);
    expect(created).toMatchObject([{ model: "openai-codex/gpt-6.2-sol", project: GARDEN }]);
  });

  it("points at the administrator for Mimic's address and key when the host names one", async () => {
    ready = false;
    mimic = "unconfigured";
    contact = "slack://user?team=T1&id=U1";
    renderSetup(GARDEN);
    expect(
      (await screen.findByRole("link", { name: "Ask your administrator" })).getAttribute("href"),
    ).toBe("slack://user?team=T1&id=U1");
  });

  it("creates on the exact model picked from the agent's list", async () => {
    const user = userEvent.setup();
    renderSetup(GARDEN);
    // Mimic answers: its models are one picker away.
    const model = await screen.findByRole("combobox", { name: "Model" });
    await user.tripleClick(model);
    await user.keyboard("opus");
    await user.click(await screen.findByRole("option", { name: /mimic\/claude-opus-5-5/u }));
    await user.click(screen.getByRole("button", { name: "Create and start" }));
    await chatOpened(GARDEN);
    expect(created).toMatchObject([{ model: "mimic/claude-opus-5-5", project: GARDEN }]);
  });

  it("blocks a removed effort even when its label becomes a literal model ID", async () => {
    const user = userEvent.setup();
    const client = renderSetup(GARDEN);
    await user.click(await screen.findByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /mimic\/claude-opus-5-5/u }));
    await user.click(screen.getByRole("combobox", { name: "Effort" }));
    await user.click(await screen.findByRole("option", { name: "steady" }));
    await waitFor(() => expect(summaryText()).toContain("at steady effort"));
    const create = screen.getByRole("button", { name: "Create and start" });

    await user.click(screen.getByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /mimic\/auto/u }));
    expect(create.getAttribute("aria-disabled")).toBe("true");
    await user.type(screen.getByLabelText("Name"), "{Enter}");
    expect(created).toEqual([]);
    await user.click(screen.getByRole("button", { name: "Cancel model change" }));

    act(() => {
      client.setQueryData(modelsQuery.queryKey, {
        efforts: { "mimic/claude-opus-5-5": ["deliberate"] },
        models: [...models, "mimic/claude-opus-5-5:steady"],
        no_tool_choice: [],
      });
    });
    expect(await screen.findByText("Effort “steady” is unavailable for this model.")).toBeTruthy();
    expect(create.getAttribute("aria-disabled")).toBe("true");
    await user.type(screen.getByLabelText("Name"), "{Enter}");
    expect(created).toEqual([]);

    await user.click(screen.getByRole("combobox", { name: "Effort" }));
    await user.click(await screen.findByRole("option", { name: "deliberate" }));
    await user.click(create);
    await chatOpened(GARDEN);
    expect(created).toMatchObject([
      { model: "mimic/claude-opus-5-5", modelEffort: "deliberate", project: GARDEN },
    ]);
  });

  it("does not turn a removed literal model into an effort on its base model", async () => {
    const user = userEvent.setup();
    const literal = "mimic/claude-opus-5-5:steady";
    models = [...models, literal];
    const client = renderSetup(GARDEN);
    await user.click(await screen.findByRole("combobox", { name: "Model" }));
    await user.click(await screen.findByRole("option", { name: /mimic\/claude-opus-5-5:steady/u }));
    await waitFor(() => expect(summaryText()).toContain(` on ${literal}.`));

    act(() => {
      client.setQueryData(modelsQuery.queryKey, {
        efforts: EFFORTS,
        models: models.filter((model) => model !== literal),
        no_tool_choice: [],
      });
    });
    expect(await screen.findByText("This model or effort is no longer available.")).toBeTruthy();
    const create = screen.getByRole("button", { name: "Create and start" });
    expect(create.getAttribute("aria-disabled")).toBe("true");
    await user.type(screen.getByLabelText("Name"), "{Enter}");
    expect(created).toEqual([]);
  });

  it("names the workspace for the owner, who can pick another or type one", async () => {
    const user = userEvent.setup();
    renderSetup(GARDEN);
    const first = await nameValue();
    expect(first).toMatch(/^[A-Z][a-z]+ [A-Z][a-z]+$/u);
    await user.click(screen.getByRole("button", { name: "Pick another name" }));
    expect(await nameValue()).not.toBe(first);
    await user.clear(screen.getByLabelText("Name"));
    await user.type(screen.getByLabelText("Name"), "Garden");
    await user.click(screen.getByRole("button", { name: "Create and start" }));
    await chatOpened(GARDEN);
    expect(created).toMatchObject([{ name: "Garden" }]);
  });

  it("refuses a name another workspace has, and an empty one, until it is changed", async () => {
    const user = userEvent.setup();
    renderSetup(GARDEN);
    await user.clear(await screen.findByLabelText("Name"));
    await user.type(screen.getByLabelText("Name"), "Castle");
    expect(await screen.findByText("Castle is taken by /perso/workspace.")).toBeTruthy();
    expect(screen.getByText("Fix the name to continue.")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Create and start" }).getAttribute("aria-disabled"),
    ).toBe("true");
    await user.clear(screen.getByLabelText("Name"));
    expect(await screen.findByText("Give the workspace a name.")).toBeTruthy();
    await user.type(screen.getByLabelText("Name"), "Garden");
    expect(
      screen.getByRole("button", { name: "Create and start" }).getAttribute("aria-disabled"),
    ).toBe("false");
  });

  it("keeps focus on Create while the workspace is created", async () => {
    // `Promise.withResolvers` is past the web tsconfig's lib.
    let release = () => {};
    holdCreate = new Promise((resolve) => {
      release = resolve;
    });
    const user = userEvent.setup();
    renderSetup(GARDEN);
    const create = await screen.findByRole("button", { name: "Create and start" });
    // The progress line's live region is in place before it speaks, so a screen reader announces it.
    const regions = screen.getAllByRole("status");
    await user.click(create);
    const pressed = await screen.findByRole("button", { name: "Creating…" });
    expect(document.activeElement).toBe(pressed);
    expect(regions).toContain(
      screen.getByText(/this can take a minute/u).closest('[role="status"]'),
    );
    release();
    await chatOpened(GARDEN);
  });

  it("opens what follows the form for a project that already has a workspace", async () => {
    renderSetup("/perso/workspace");
    expect(await screen.findByRole("heading", { level: 1, name: "Configure Castle" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Create and start" })).toBeNull();
    // "All settings" opens the settings page.
    const all = new URL(
      screen.getByRole("link", { name: "All settings" }).getAttribute("href") ?? "",
      "http://x",
    );
    expect(all.pathname).toBe("/settings");
    expect(all.searchParams.get("project")).toBe("/perso/workspace");
  });
});

describe("a create refused", () => {
  it("before anything started says nothing was created, and keeps the form to create again", async () => {
    refuseEarly = "that name is taken on this Mac";
    const user = userEvent.setup();
    renderSetup(GARDEN);
    await user.click(await screen.findByRole("button", { name: "Create and start" }));
    const report = await screen.findByRole("alert");
    expect(report.textContent).toContain("Nothing was created: that name is taken on this Mac");
    expect(report.textContent).toContain("Change what the reason points to, then create again.");
    expect(screen.getByRole("button", { name: "Create and start" })).toBeTruthy();
    expect(created).toEqual([]);
  });

  it("when what it left cannot be read, says creating stopped and to reload to see", async () => {
    refuseEarly = "tmux: no server";
    downAfterRefusal = true;
    const user = userEvent.setup();
    renderSetup(GARDEN);
    await user.click(await screen.findByRole("button", { name: "Create and start" }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain("Creating stopped: tmux: no server"),
    );
    expect(screen.getByRole("alert").textContent).toContain(
      "Whether anything was created could not be read; reload the page to see.",
    );
  });
});

describe("a Mac whose session host does not answer", () => {
  it("offers no Create, and says the service that runs sessions is not answering", async () => {
    hostUp = false;
    renderSetup(GARDEN);
    expect(
      await screen.findByText("The service that runs sessions is not answering."),
    ).toBeTruthy();
    const create = screen.getByRole("button", { name: "Create and start" });
    expect(create.getAttribute("aria-disabled")).toBe("true");
    await userEvent.click(create);
    expect(created).toEqual([]);
  });
});

/** The snapshot with these sessions recorded on the workspace whose main session is `Lead`. */
function withSessions(
  sessions: readonly { readonly name: string; readonly retired: string | null }[],
) {
  const [first] = fixture.table.sessions;
  return {
    ...fixture,
    table: { ...fixture.table, sessions: sessions.map((a) => ({ ...first, ...a })) },
  };
}

function defer<T>() {
  let resolve: (value: T) => void = () => {
    throw new Error("The request has no response resolver");
  };
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

describe("a create that stopped partway", () => {
  it("recovers from a refused create without waiting for or trusting an older workspaces read", async () => {
    const post = defer<void>();
    const postStarted = defer<void>();
    const olderGet = defer<WorkspaceListing[]>();
    const olderGetStarted = defer<void>();
    const recoveryGet = defer<void>();
    const previous = workspaces;
    holdCreate = post.promise;
    createStarted = postStarted.resolve;
    refuseCreate = "tmux: session agent-2 died";

    const client = renderSetup(GARDEN);
    try {
      await userEvent.click(await screen.findByRole("button", { name: "Create and start" }));
      await postStarted.promise;
      readWorkspaces = () => {
        olderGetStarted.resolve();
        return olderGet.promise;
      };
      const refetch = client.invalidateQueries({
        exact: true,
        queryKey: workspacesQuery.queryKey,
      });
      await olderGetStarted.promise;
      readWorkspaces = async () => {
        await recoveryGet.promise;
        return workspaces;
      };
      post.resolve();

      await waitFor(() => expect(created).toHaveLength(1));
      expect(screen.queryByRole("alert")).toBeNull();
      recoveryGet.resolve();
      const report = await screen.findByRole("alert");
      expect(report.textContent).toContain(
        "The workspace exists, but creating it stopped before the end.",
      );
      await act(async () => {
        olderGet.resolve(previous);
        await refetch;
      });
      expect(client.getQueryData(workspacesQuery.queryKey)).toEqual(workspaces);
    } finally {
      post.resolve();
      recoveryGet.resolve();
      olderGet.resolve(previous);
    }
  });

  /** Creates against a server that records the workspace, then refuses; resolves to the report. */
  async function createPartway(): Promise<HTMLElement> {
    refuseCreate = "tmux: session agent-2 died";
    const user = userEvent.setup();
    renderSetup(GARDEN);
    await user.click(await screen.findByRole("button", { name: "Create and start" }));
    return screen.findByRole("alert");
  }

  it("says the workspace exists and folds the server's words, with no roll call while the snapshot has none", async () => {
    snapshot = { ...fixture, table: null };
    const report = await createPartway();
    expect(report.textContent).toContain(
      "The workspace exists, but creating it stopped before the end.",
    );
    expect(report.textContent).not.toContain("It has");
    expect(within(report).getByText("Technical detail")).toBeTruthy();
    expect(within(report).getByText("tmux: session agent-2 died")).toBeTruthy();
  });

  it("says no session started when the snapshot records only the main session and the retired", async () => {
    snapshot = withSessions([
      { name: "Lead", retired: null },
      { name: "Old", retired: "2027-01-15T09:00:00Z" },
    ]);
    const report = await createPartway();
    expect(
      await within(report).findByText("It has Lead, the lead; no agent started."),
    ).toBeTruthy();
  });

  it("names the sessions recorded so far, leaving out the main session and the retired", async () => {
    snapshot = withSessions([
      { name: "Lead", retired: null },
      { name: "Ann", retired: null },
      { name: "Old", retired: "2027-01-15T09:00:00Z" },
      { name: "Bob", retired: null },
    ]);
    const report = await createPartway();
    expect(
      await within(report).findByText(
        "It has Lead, the lead, and 2 agents: Ann, Bob. The panel shows which of them run.",
      ),
    ).toBeTruthy();
  });
});
