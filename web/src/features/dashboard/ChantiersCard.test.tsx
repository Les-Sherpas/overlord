import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { DockProvider } from "@/features/dock/DockProvider";
import { lastNotice } from "@/test/notices";
import { Dashboard } from "./Dashboard";

const PROJECT = "/test/workspace";

const SEO = {
  steps: [
    {
      line: "- [~] Réoptimiser les pages · 40%",
      percent: 40,
      position: 0,
      state: "doing",
      text: "Réoptimiser les pages",
    },
    { line: "- [ ] Corriger le gabarit", position: 1, state: "todo", text: "Corriger le gabarit" },
  ],
  title: "SEO",
};

let view: unknown;
let calls: Call[] = [];

beforeEach(() => {
  view = {
    chantiers: [SEO],
    configured: true,
    default_section: "To do",
    done: [],
    titles: ["SEO", "Later"],
    week_start: "wednesday",
  };
  calls = serve({
    "GET /api/chantiers": () => view,
    "GET /api/plugins": () => ({ overlord_version: "10.1.0", plugins: [], plugins_enabled: true }),
    "GET /api/snapshot": () => fixture,
    "POST /api/chantiers/add": () => view,
    "POST /api/chantiers/done": () => view,
    "POST /api/chantiers/undone": () => view,
  });
});

function renderDashboard() {
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project={PROJECT}>
        <Dashboard />
      </DockProvider>
    ),
  });
  const router = createRouter({ history: createMemoryHistory(), routeTree: root });
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
}

describe("the Chantiers card", () => {
  it("lists the open steps under their chantier, a step in progress with its percent", async () => {
    renderDashboard();
    const card = await screen.findByRole("region", { name: "Chantiers" });
    const seo = within(card).getByRole("region", { name: "SEO" });
    expect(within(seo).getAllByRole("listitem")).toHaveLength(2);
    expect(within(seo).getByText("doing · 40%")).toBeTruthy();
  });

  it("stays drawn with nothing left to do, so a step can be added", async () => {
    view = {
      chantiers: [],
      configured: true,
      default_section: "To do",
      done: [],
      titles: ["SEO"],
      week_start: "wednesday",
    };
    renderDashboard();
    const card = await screen.findByRole("region", { name: "Chantiers" });
    expect(within(card).getByText("Nothing left to do.")).toBeTruthy();
    expect(within(card).getByRole("textbox", { name: "New step" })).toBeTruthy();
  });

  it("is not drawn while the files are not set", async () => {
    view = { chantiers: [], configured: false, default_section: "To do", done: [], titles: [] };
    renderDashboard();
    await screen.findByText("Want another card", { exact: false });
    await waitFor(() => expect(calls.some((c) => c.path === "/api/chantiers")).toBe(true));
    expect(screen.queryByRole("region", { name: "Chantiers" })).toBeNull();
  });

  it("ticks a step by name and chantier, then offers Undo for six seconds, which sends the line and its place back", async () => {
    renderDashboard();
    await userEvent.click(await screen.findByRole("button", { name: "Tick: Corriger le gabarit" }));
    await waitFor(() =>
      expect(
        calls.find((c) => c.method === "POST" && c.path === "/api/chantiers/done"),
      ).toMatchObject({
        body: { chantier: "SEO", text: "Corriger le gabarit" },
        query: { project: PROJECT },
      }),
    );
    await waitFor(() =>
      expect(lastNotice()).toMatchObject({ kind: "success", title: "Done", undo: { ms: 6000 } }),
    );
    lastNotice()?.undo?.run();
    await waitFor(() =>
      expect(
        calls.find((c) => c.method === "POST" && c.path === "/api/chantiers/undone"),
      ).toMatchObject({
        body: {
          chantier: "SEO",
          line: "- [ ] Corriger le gabarit",
          position: 1,
          text: "Corriger le gabarit",
        },
      }),
    );
  });

  it("says why when the file cannot be read, instead of an empty card", async () => {
    view = {
      chantiers: [],
      configured: true,
      default_section: "To do",
      done: [],
      error: "No such file",
      titles: [],
      week_start: "wednesday",
    };
    renderDashboard();
    expect(await screen.findByText("Can't read the chantiers file: No such file")).toBeTruthy();
  });

  it("adds a step on Enter under the default section, or under the chantier picked, and empties the field", async () => {
    renderDashboard();
    const field = await screen.findByRole("textbox", { name: "New step" });
    const picker = screen.getByRole("combobox", { name: "Chantier of the new step" });
    expect(
      within(picker)
        .getAllByRole("option")
        .map((o) => o.textContent),
    ).toEqual(["To do", "SEO", "Later"]);
    await userEvent.type(field, "Écrire le brief{Enter}");
    await waitFor(() =>
      expect(calls.find((c) => c.path === "/api/chantiers/add")).toMatchObject({
        body: { chantier: "To do", text: "Écrire le brief" },
      }),
    );
    expect((field as HTMLInputElement).value).toBe("");
    await userEvent.selectOptions(picker, "SEO");
    await userEvent.type(field, "   {Enter}");
    await userEvent.type(field, "Relire{Enter}");
    await waitFor(() =>
      expect(calls.filter((c) => c.path === "/api/chantiers/add").map((c) => c.body)).toEqual([
        { chantier: "To do", text: "Écrire le brief" },
        { chantier: "SEO", text: "Relire" },
      ]),
    );
  });
});

describe("the Weekly card", () => {
  const dayMonth = (daysBack: number) => {
    const d = new Date(Date.now() - daysBack * 86_400_000);
    return `${String(d.getDate()).padStart(2, "0")}/${String(d.getMonth() + 1).padStart(2, "0")}`;
  };

  it("lists the steps in progress and done this week, goes a week back, and copies Markdown", async () => {
    view = {
      ...(view as object),
      done: [
        {
          steps: [`Publier le guide · fait ${dayMonth(0)}`, `Plus ancien · fait ${dayMonth(7)}`],
          title: "SEO",
        },
      ],
    };
    // The setup stands in for the clipboard; clicks go through fireEvent: a pointer on the card head starts its drag.
    userEvent.setup();
    renderDashboard();
    const card = await screen.findByRole("region", { name: "Weekly" });
    expect(within(card).getByText("Réoptimiser les pages · 40%")).toBeTruthy();
    expect(within(card).getByText("Publier le guide")).toBeTruthy();
    expect(within(card).queryByText("Plus ancien")).toBeNull();
    expect(within(card).getByRole("button", { name: "Next week" })).toHaveProperty(
      "disabled",
      true,
    );

    fireEvent.click(within(card).getByRole("button", { name: "Previous week" }));
    expect(within(card).getByText("Plus ancien")).toBeTruthy();
    expect(within(card).queryByText("Publier le guide")).toBeNull();
    expect(within(card).queryByText("Chantiers in progress")).toBeNull();

    fireEvent.click(within(card).getByRole("button", { name: "Next week" }));
    fireEvent.click(within(card).getByRole("button", { name: "Copy as Markdown" }));
    const copied = await waitFor(async () => {
      const text = await navigator.clipboard.readText();
      expect(text).not.toBe("");
      return text;
    });
    expect(copied).toContain(
      "## Chantiers in progress\n\n### SEO\n- Réoptimiser les pages · 40%\n",
    );
    expect(copied).toContain("### SEO\n- Publier le guide\n");
  });
});
