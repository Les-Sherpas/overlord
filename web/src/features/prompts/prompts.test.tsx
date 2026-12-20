import { configureApi } from "@overlord/api/client";
import { type Routes, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import {
  SAMPLE_ASSEMBLY,
  SAMPLE_PROMPT,
  SAMPLE_PROMPT_UNLABELLED,
  SAMPLE_SESSION,
  SAMPLE_STATUS,
} from "@overlord/api/testing/prompts";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { beforeAll, describe, expect, it } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { DockProvider, useDock } from "@/features/dock/DockProvider";
import { DockTabs } from "@/features/dock/DockTabs";
import { webPlatform } from "@/platform";
import { closeOfTab } from "@/test/dockTabs";
import { RoleFinalPrompt } from "./RoleFinalPrompt";
import { SessionPromptTab } from "./SessionPromptTab";

const ROUTES: Routes = {
  "GET /api/roles/:role/assembly": () => SAMPLE_ASSEMBLY,
  "GET /api/sessions/:id/status": () => SAMPLE_STATUS,
  "GET /api/sessions/:id/system-prompt": () => SAMPLE_PROMPT,
  "GET /api/snapshot": () => fixture,
};

async function renderInDock(children: ReactNode) {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lark" project="/w" workspace="w">
        {children}
      </DockProvider>
    ),
  });
  const router = createRouter({
    history: createMemoryHistory({ initialEntries: ["/"] }),
    routeTree: root,
  });
  await router.load();
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <TooltipProvider delay={0}>
        <RouterProvider router={router} />
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

function Opener() {
  const dock = useDock();
  return (
    <button onClick={() => dock.prompts.open(SAMPLE_SESSION)} type="button">
      open
    </button>
  );
}

beforeAll(() => {
  configureApi(webPlatform, new QueryClient());
});

describe("a session's prompt tab", () => {
  it("opens once per session in the strip, named after it, and closes from its ×", async () => {
    serve(ROUTES);
    await renderInDock(
      <>
        <DockTabs edge="fold" />
        <Opener />
      </>,
    );
    await userEvent.click(screen.getByRole("button", { name: "open" }));
    await userEvent.click(screen.getByRole("button", { name: "open" }));
    const tab = await screen.findByRole("tab", { name: `Prompt · ${SAMPLE_SESSION}` });
    expect(tab.getAttribute("aria-selected")).toBe("true");
    expect(screen.getAllByRole("tab")).toHaveLength(2);
    await userEvent.click(
      await closeOfTab(`Prompt · ${SAMPLE_SESSION}`, `Close Prompt · ${SAMPLE_SESSION} (Delete)`),
    );
    await waitFor(() => expect(screen.getAllByRole("tab")).toHaveLength(1));
  });

  it("shows every piece under its source, folds the tools, and hides a source on request", async () => {
    serve(ROUTES);
    await renderInDock(<SessionPromptTab session={SAMPLE_SESSION} />);
    expect(await screen.findByText("Exact, as omp holds it · labelled by omp")).toBeTruthy();
    expect(screen.getByText("repo · context file · AGENTS.md")).toBeTruthy();
    expect(screen.getByText("/home/ada/src/inkwell/AGENTS.md")).toBeTruthy();
    expect(screen.getByText("overlord · session prompt file")).toBeTruthy();
    expect(screen.getByText("overlord · MCP instructions")).toBeTruthy();
    expect(screen.getByText("skills · catalog · 2 skills")).toBeTruthy();
    const tools = screen.getByText(/Tools offered/u).closest("details");
    expect(tools?.textContent).toContain("mcp__acme_docs_search: Search the Acme handbook.");
    await userEvent.click(screen.getByRole("button", { name: "repo pieces" }));
    expect(screen.queryByText("repo · context file · AGENTS.md")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "repo pieces" }));
    expect(screen.getByText("repo · context file · AGENTS.md")).toBeTruthy();
  });

  it("shows the first lines of a long piece and the rest on request", async () => {
    serve(ROUTES);
    await renderInDock(<SessionPromptTab session={SAMPLE_SESSION} />);
    const more = await screen.findByRole("button", { name: "Show all 31 lines" });
    const piece = more.closest("li");
    expect(piece?.textContent).not.toContain("Rule 30 of the base prompt");
    await userEvent.click(more);
    expect(piece?.textContent).toContain("Rule 30 of the base prompt");
  });

  it("says when only Overlord's texts are labelled, and each problem", async () => {
    serve({ ...ROUTES, "GET /api/sessions/:id/system-prompt": () => SAMPLE_PROMPT_UNLABELLED });
    await renderInDock(<SessionPromptTab session={SAMPLE_SESSION} />);
    expect(
      await screen.findByText("Exact, as omp holds it · only Overlord's texts are labelled"),
    ).toBeTruthy();
    expect(
      screen.getByText(
        "/home/ada/.local/state/overlord/briefs/copper-field/Quill-7c1e.md:4 holds @notes/style.md, which omp replaces with that file's text.",
      ),
    ).toBeTruthy();
  });

  it("switches to the preview of the session's role", async () => {
    serve(ROUTES);
    await renderInDock(<SessionPromptTab session={SAMPLE_SESSION} />);
    await userEvent.click(await screen.findByRole("button", { name: "The worker role now" }));
    const preview = await screen.findByRole("region", { name: "Final prompt of the worker role" });
    expect(within(preview).getByText("overlord · worker · house-style")).toBeTruthy();
    expect(within(preview).getByText("yours")).toBeTruthy();
    expect(within(preview).getByText("overlord · merge · header")).toBeTruthy();
  });

  it("says why a prompt cannot be read, and reads it again on request", async () => {
    let answers = 0;
    serve({
      ...ROUTES,
      "GET /api/sessions/:id/system-prompt": () => {
        answers += 1;
        return answers === 1
          ? Response.json({ error: "Quill-7c1e is not running" }, { status: 409 })
          : SAMPLE_PROMPT;
      },
    });
    await renderInDock(<SessionPromptTab session={SAMPLE_SESSION} />);
    expect(
      await screen.findByText(
        `Couldn't read ${SAMPLE_SESSION}'s prompt: Quill-7c1e is not running`,
      ),
    ).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Read again" }));
    expect(await screen.findByText("repo · context file · AGENTS.md")).toBeTruthy();
  });
});

describe("a role's Final prompt", () => {
  it("says what it previews and why a read failed", async () => {
    serve({
      ...ROUTES,
      "GET /api/roles/:role/assembly": () =>
        Response.json({ error: "the orchestrator role's prompt does not render" }, { status: 409 }),
    });
    await renderInDock(<RoleFinalPrompt project="/w" roleId="orchestrator" />);
    expect(
      await screen.findByText(
        "Couldn't read the orchestrator role's prompt: the orchestrator role's prompt does not render",
      ),
    ).toBeTruthy();
  });

  it("marks Overlord's own texts generated and folds its tools into one Tools layer", async () => {
    serve(ROUTES);
    await renderInDock(<RoleFinalPrompt project="/w" roleId="worker" />);
    const preview = await screen.findByRole("region", { name: "Final prompt of the worker role" });
    expect(within(preview).getByText("overlord · MCP instructions")).toBeTruthy();
    expect(within(preview).getByText("overlord · worker · peers")).toBeTruthy();
    const pieces = within(preview).getByText("overlord · MCP instructions").closest("ol");
    if (pieces === null) {
      throw new Error("the pieces are no list");
    }
    expect(within(pieces).getAllByText("generated by Overlord")).toHaveLength(3);
    const tools = within(preview)
      .getByText(/^Tools/u)
      .closest("details");
    expect(tools?.open).toBe(false);
    expect(tools?.textContent).toContain("subject_note: Add a milestone note");
    expect(tools?.textContent).toContain("2");
  });
});
