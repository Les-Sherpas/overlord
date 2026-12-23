import { client } from "@overlord/api/client/client.gen";
import type { SessionModel, SettingRow, Settings } from "@overlord/api/client/types.gen";
import { ROLES } from "@overlord/api/testing/roles";
import { SETTLE_MS } from "@overlord/core/announce";
import { modelSelection } from "@overlord/core/models";
import { sectionMeta } from "@overlord/core/settings/story-fixture";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/organisms/Sidebar";
import { stubMatchMedia } from "@/test/matchMedia";
import { SettingsPage } from "./SettingsPage";

const row = (o: Partial<SettingRow> & Pick<SettingRow, "id" | "label">): SettingRow => ({
  applies: "live",
  changed: false,
  control: { k: "switch" },
  note: "n",
  section: "Merge",
  set: ["x"],
  source: "s",
  value: "off",
  visible: true,
  ...o,
});

const SETTINGS: Settings = {
  rows: [
    row({ id: "merge.auto", label: "Auto merge" }),
    row({
      direct: true,
      id: "merge.hold",
      label: "Hold every merge",
      note: "On: no slot is called.",
      value: "on",
    }),
    row({
      control: { k: "enum", values: ["merge", "squash"] },
      id: "merge.fast-method",
      label: "Fast merge method",
      section: "Merge",
      value: "squash",
    }),
    row({
      id: "scout.source.slack",
      label: "Scout for Slack",
      remove: ["scout", "remove", "--source", "slack"],
      part: "Scouts",
      section: "Integrations",
      toggle: { enabled: true, off: ["x"], on: ["x"] },
      value: "on",
    }),
    row({
      id: "scout.source.gmail-work",
      label: "Scout for Gmail (work)",
      remove: ["scout", "remove", "--source", "gmail-work"],
      part: "Scouts",
      section: "Integrations",
      toggle: { enabled: false, off: ["x"], on: ["x"] },
    }),
    row({
      id: "vigie.enabled",
      label: "Todos from Vigie",
      note: "On: the Inbox and the todo tools appear. Off: they are hidden; the todos stay in Vigie.",
      section: "Integrations",
      value: "on",
    }),
    row({
      control: { k: "text" },
      id: "vigie.url",
      label: "Vigie address",
      section: "Integrations",
      value: "http://localhost:9000",
    }),
    row({ changed: true, default: "off", id: "merge.fast", label: "Fast path", value: "on" }),
    row({
      changed: true,
      control: {
        k: "submenu",
        options: [
          { label: "Merge commit", value: "merge" },
          { label: "Squash and merge", value: "squash" },
        ],
      },
      default: "squash",
      direct: true,
      id: "merge.default-method",
      label: "Squash policy",
      value: "merge",
    }),
    row({
      control: { k: "text" },
      id: "merge.github-token",
      label: "GitHub token",
      secret: true,
      value: null,
    }),
    row({
      control: { k: "text" },
      default: "queued",
      id: "vocab.state.ticket.queued",
      label: "state.ticket.queued",
      section: "Vocabulary",
      value: "queued",
    }),
    row({
      control: { k: "text" },
      id: "workspace.name",
      label: "Workspace name",
      section: "Panel",
      value: "",
    }),
    row({
      control: { k: "model" },
      env: { mode: "fallback", name: "OVERLORD_MODEL" },
      id: "model.agent.Ann",
      label: "Agent Ann",
      section: "Panel",
      value: "mimic/one",
    }),
    row({
      control: { enforce: "tool", k: "model" },
      id: "watchers.model",
      label: "Watchers: model",
      section: "Panel",
      value: "mimic/two",
    }),
    row({
      control: { k: "model" },
      default: "anthropic/claude-opus-5-5:high",
      id: "model.agent.Bob",
      label: "Agent Bob",
      section: "Panel",
      value: "anthropic/claude-opus-5-5:high",
    }),
    row({
      changed: true,
      control: { k: "model" },
      default: "mimic/one",
      id: "footprint.model",
      label: "Footprint model",
      section: "Panel",
      value: "mimic/two",
    }),
    row({
      control: { k: "model" },
      id: "model.fallback",
      label: "Fallback model",
      section: "Panel",
      value: "",
    }),
  ],
  sections: sectionMeta("Merge", "Integrations", "Panel", "Vocabulary"),
};

type Call = { readonly method: string; readonly path: string; readonly body: unknown };

const MODEL_LIST = {
  efforts: {},
  thinking: {},
  models: ["mimic/one", "mimic/two", "openrouter/three"],
  no_tool_choice: ["mimic/two"],
};
let servedModels: typeof MODEL_LIST & { no_tools?: string[]; no_messages?: string[] } = MODEL_LIST;
let calls: Call[] = [];
/** What overlordd answers a write: the row as given back, or this refusal. */
let refusal: string | null = null;
/** The payload a settings read answers: `SETTINGS`, or what a test swaps in before it mounts the page. */
let served: Settings = SETTINGS;
/** What overlordd answers a settings read instead of the settings: an outage. */
let readDown: string | null = null;

async function fakeOverlordd(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const request = new Request(input, init);
  const url = new URL(request.url);
  const body = request.method === "PUT" ? await request.json() : null;
  calls.push({ body, method: request.method, path: url.pathname });
  if (request.method === "GET") {
    if (url.pathname === "/api/models") {
      return Response.json(
        url.searchParams.get("kind") === "embedding"
          ? {
              models: ["example-embed-v2"],
              efforts: { "example-embed-v2": [] },
              no_tool_choice: [],
            }
          : servedModels,
      );
    }
    if (url.pathname === "/api/sources/icons") {
      return Response.json({ icons: [] });
    }
    if (url.pathname === "/api/mcp-servers") {
      return Response.json({ servers: [] });
    }
    if (url.pathname === "/api/skills") {
      return Response.json({ skills: [] });
    }
    if (url.pathname === "/api/plugins") {
      return Response.json({ overlord_version: "1.0.0", plugins: [], plugins_enabled: true });
    }
    if (url.pathname === "/api/plugins/marketplaces") {
      return Response.json({ marketplaces: [] });
    }
    if (url.pathname === "/api/roles") {
      // The main session starts on Claude Opus 5.5: what a model row with none of its own names.
      return Response.json({
        roles: ROLES.roles.map((r) =>
          r.role === "lead"
            ? { ...r, model: { ...r.model, startsOn: "anthropic/claude-opus-5-5:high" } }
            : r,
        ),
      });
    }
    return readDown === null
      ? Response.json(served)
      : Response.json({ error: readDown }, { status: 503 });
  }
  if (refusal !== null) {
    return Response.json({ error: refusal }, { status: 409 });
  }
  if (url.pathname.endsWith("/remove")) {
    return Response.json({ removed: url.pathname.split("/").at(-2) });
  }
  const modelWrite = request.method === "PUT" && url.pathname.endsWith("/model");
  const id = decodeURIComponent(url.pathname.split("/").at(modelWrite ? -2 : -1) ?? "");
  if (modelWrite) {
    const { model, thinking } = body as SessionModel;
    const value = modelSelection(model, thinking);
    const rows = served.rows.map((r) => (r.id === id ? { ...r, value, changed: true } : r));
    served = {
      ...served,
      rows,
      modelChoices: { ...served.modelChoices, [id]: { model, thinking } },
    };
    return Response.json(rows.find((r) => r.id === id));
  }
  return Response.json(SETTINGS.rows.find((r) => r.id === id));
}

const writes = (): Call[] => calls.filter((c) => c.method !== "GET");

/** How far the harness's URL lags behind the page, as the router's navigation does. */
const URL_LAG_MS = 30;

/** The page as the route drives it: the section and the search held where the URL would hold them, a little late. */
/** The searches the page handed to the URL, in order. */
let queried: string[] = [];
function Harness() {
  const [view, setView] = useState({ q: "", section: "" });
  return (
    <SettingsPage
      onQuery={(q) => {
        queried.push(q);
        setTimeout(() => setView((v) => ({ ...v, q })), URL_LAG_MS);
      }}
      onSection={(section) => setTimeout(() => setView((v) => ({ ...v, section })), URL_LAG_MS)}
      project="/perso/workspace"
      query={view.q}
      section={view.section}
    />
  );
}

/** The section list. */
const nav = () => screen.getByRole("navigation", { name: "Settings sections" });

/** Opens a section from the list. */
async function open(name: RegExp | string): Promise<void> {
  const list = await screen.findByRole("navigation", { name: "Settings sections" });
  await userEvent.click(await within(list).findByRole("button", { name }));
}

/** Opens a folded part by its title. */
async function unfold(title: string): Promise<void> {
  await userEvent.click(screen.getByRole("button", { name: new RegExp(`^${title},`, "u") }));
}

function mount(): void {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <SidebarProvider>
        <Harness />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  queried = [];
  calls = [];
  readDown = null;
  refusal = null;
  served = SETTINGS;
  servedModels = MODEL_LIST;
  client.setConfig({ baseUrl: "http://workspace.test", fetch: fakeOverlordd });
  mount();
});

afterEach(cleanup);

describe("the Integrations section", () => {
  it("lists Scouts' rows under their own heading after Vigie's while Vigie is on", async () => {
    await open(/^Integrations/u);
    const pane = await screen.findByRole("region", { name: "Integrations and plugins" });
    expect(
      screen.getByRole("switch", { name: "Todos from Vigie" }).getAttribute("aria-checked"),
    ).toBe("true");
    const headings = within(pane)
      .getAllByRole("heading", { level: 3 })
      .map((h) => h.textContent);
    expect(headings.slice(0, 1)).toEqual(["Scouts"]);
    expect(await screen.findByRole("button", { name: "Remove Scout for Slack" })).toBeTruthy();
  });

  it("draws MCP servers, Skills, Plugins and Marketplaces under their own headings, once each", async () => {
    await open(/^Integrations/u);
    const pane = await screen.findByRole("region", { name: "Integrations and plugins" });
    const headings = within(pane)
      .getAllByRole("heading", { level: 3 })
      .map((h) => h.textContent);
    for (const title of ["MCP servers", "Skills", "Plugins", "Marketplaces"]) {
      expect(headings.filter((h) => h === title)).toEqual([title]);
    }
  });

  it.each([
    ["Plugins", "desktop"],
    ["Plugins", "phone"],
    ["Skills", "desktop"],
    ["Skills", "phone"],
  ] as const)(
    "reveals Marketplaces from %s without leaving Integrations on %s",
    async (origin, layout) => {
      if (layout === "phone") {
        cleanup();
        stubMatchMedia(true);
        mount();
      }
      await open(/^Integrations/u);
      const pane = within(await screen.findByRole("region", { name: "Integrations and plugins" }));
      const skills = pane.getByRole("region", { name: "Skills" });
      const manage = pane
        .getAllByRole("button", { name: "Manage marketplaces" })
        .find((button) => skills.contains(button) === (origin === "Skills"));
      if (manage === undefined) {
        throw new Error(`Missing ${origin}' Manage marketplaces button`);
      }
      const target = pane.getByRole("heading", { name: "Marketplaces" });
      const scroll = vi.fn();
      Object.defineProperty(target, "scrollIntoView", { value: scroll });

      await userEvent.click(manage);

      expect(document.activeElement).toBe(target);
      expect(scroll).toHaveBeenCalledWith({ block: "center" });
      expect(target.closest("[hidden]")).toBeNull();
    },
  );

  it("keeps the section and its Vigie switch while Vigie is off, with no Scouts heading", async () => {
    cleanup();
    served = {
      ...SETTINGS,
      rows: SETTINGS.rows
        .filter((r) => r.part !== "Scouts")
        .map((r) => (r.id === "vigie.enabled" ? { ...r, value: "off" } : r)),
    };
    mount();
    await open(/^Integrations/u);
    const pane = await screen.findByRole("region", { name: "Integrations and plugins" });
    expect(within(pane).queryByRole("heading", { level: 3, name: "Scouts" })).toBeNull();
    expect(
      screen.getByRole("switch", { name: "Todos from Vigie" }).getAttribute("aria-checked"),
    ).toBe("false");
    expect(screen.getByText(/the todos stay in Vigie/u)).toBeTruthy();
  });
});

describe("the settings page", () => {
  it("asks before a direct row's write, and writes on the button that names the change", async () => {
    await open(/^Merge/u);
    await userEvent.click(await screen.findByRole("switch", { name: "Hold every merge" }));
    expect(await screen.findByText("Turn this off?")).toBeTruthy();
    expect(
      within(screen.getByRole("alertdialog")).getByText("On: no slot is called."),
    ).toBeTruthy();
    expect(writes()).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Turn off" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        {
          body: { value: "off" },
          method: "PUT",
          path: "/api/settings/merge.hold",
        },
      ]),
    );
  });

  it("keeps keyboard focus on a field through its save, and says it saved", async () => {
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Workspace name" });
    await userEvent.type(field, "home{Enter}");
    await waitFor(() =>
      expect(screen.getByRole("status").textContent).toBe("Workspace name saved, applies now."),
    );
    expect(document.activeElement).toBe(field);
  });

  it("keeps keyboard focus on a field whose save is refused", async () => {
    refusal = "the address does not answer";
    // An answer that takes a moment, as over a network: the field is disabled while it waits.
    client.setConfig({
      fetch: async (input: RequestInfo | URL, init?: RequestInit) => {
        // The test lib has no `Promise.withResolvers`.
        await new Promise<void>((resolve) => setTimeout(resolve, 20));
        return fakeOverlordd(input, init);
      },
    });
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Workspace name" });
    // A browser drops focus from a control that is disabled (it is, while it writes); jsdom keeps it.
    const fixup = new MutationObserver(() => (field.disabled ? field.blur() : undefined));
    fixup.observe(field, { attributeFilter: ["disabled"] });
    await userEvent.type(field, "home{Enter}");
    expect((await screen.findByRole("alert")).textContent).toBe(
      "Not savedthe address does not answer",
    );
    fixup.disconnect();
    expect(document.activeElement).toBe(field);
  });

  it("says beside a refused model pick that Save tries it again and Revert goes back", async () => {
    refusal = "no such model";
    await open(/^Panel/u);
    await userEvent.click(screen.getByRole<HTMLInputElement>("combobox", { name: "Agent Ann" }));
    await userEvent.click(await screen.findByText("openrouter/three"));
    expect(await screen.findByRole("alert")).toBeTruthy();
    const item = screen.getByRole("combobox", { name: "Agent Ann" }).closest("[data-setting]");
    expect(item?.textContent).toContain("Save tries again; Revert goes back.");
    expect(within(item as HTMLElement).getByRole("button", { name: "Save" })).toBeTruthy();
  });

  it("sets what a label or a note holds between backticks as code, with no backticks shown", async () => {
    cleanup();
    served = {
      ...SETTINGS,
      rows: [
        row({
          id: "merge.admin",
          label: "Land past the base branch policy (`merge.admin`)",
          note: "No session merges: `gh pr merge` is refused to all.",
        }),
      ],
    };
    mount();
    await open(/^Merge/u);
    const item = (await screen.findByRole("switch")).closest("[data-setting]") as HTMLElement;
    expect(item.textContent).not.toContain("`");
    expect([...item.querySelectorAll("code")].map((c) => c.textContent)).toEqual([
      "merge.admin",
      "gh pr merge",
    ]);
  });

  it("says what an unnamed workspace is shown as in its empty name field", async () => {
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("textbox", { name: "Workspace name" });
    expect(field.placeholder).toBe("Shown as /perso/workspace");
  });

  it("writes any other row at once, says it saved, and shows a refusal that can be dismissed", async () => {
    await userEvent.click(await screen.findByRole("switch", { name: "Auto merge" }));
    expect((await screen.findByText(/^Saved/u)).textContent).toBe("Saved · applies now");
    refusal = "only the user turns this on";
    await userEvent.click(await screen.findByRole("switch", { name: "Auto merge" }));
    const refused = await screen.findByRole("alert");
    expect(refused.dataset.callout).toBe("fault");
    expect(refused.textContent).toBe("Not savedonly the user turns this on");
    expect(screen.queryByText(/^Saved/u)).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Dismiss the error" }));
    expect(screen.queryByRole("alert")).toBeNull();
    expect(writes()).toEqual([
      { body: { value: "on" }, method: "PUT", path: "/api/settings/merge.auto" },
      { body: { value: "on" }, method: "PUT", path: "/api/settings/merge.auto" },
    ]);
  });

  it("resets a changed row to its default", async () => {
    await userEvent.click(await screen.findByRole("button", { name: "Reset Fast path" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: null, method: "DELETE", path: "/api/settings/merge.fast" },
      ]),
    );
  });

  it("empties a secret's field once its write lands, and keeps it when the write is refused", async () => {
    const field = await screen.findByLabelText<HTMLInputElement>("GitHub token");
    await userEvent.type(field, "s3cret");
    refusal = "GitHub refused the token";
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    expect((await screen.findByRole("alert")).textContent).toBe(
      "Not savedGitHub refused the token",
    );
    expect(screen.getByLabelText<HTMLInputElement>("GitHub token").value).toBe("s3cret");
    refusal = null;
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(screen.getByLabelText<HTMLInputElement>("GitHub token").value).toBe(""),
    );
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
    expect(writes()).toEqual([
      { body: { value: "s3cret" }, method: "PUT", path: "/api/settings/merge.github-token" },
      { body: { value: "s3cret" }, method: "PUT", path: "/api/settings/merge.github-token" },
    ]);
  });

  it("keeps a half-typed field across a section switch", async () => {
    await open(/^Panel/u);
    await userEvent.type(screen.getByLabelText("Workspace name"), "Home");
    await open(/^Merge/u);
    await open(/^Panel/u);
    expect(screen.getByLabelText<HTMLInputElement>("Workspace name").value).toBe("Home");
  });

  it("keeps every pane and its half-typed field when a re-read fails, and says so above them", async () => {
    await open(/^Panel/u);
    await userEvent.type(screen.getByLabelText("Workspace name"), "Home");
    await open(/^Merge/u);
    readDown = "overlordd is restarting";
    // A landed write reads the whole page again, and that read fails. The section's rows are read after the click that
    // opened it, so the switch is awaited rather than expected at once.
    await userEvent.click(await screen.findByRole("switch", { name: "Auto merge" }));
    const pane = screen.getByRole("region", { name: "Settings pane" });
    await waitFor(() =>
      expect(
        within(pane)
          .getAllByRole("alert")
          .map((a) => a.textContent),
      ).toContain("Settings not readoverlordd is restartingTry again"),
    );
    expect(await screen.findByRole("switch", { name: "Auto merge" })).toBeTruthy();
    await open(/^Panel/u);
    expect(screen.getByLabelText<HTMLInputElement>("Workspace name").value).toBe("Home");
    readDown = null;
    await userEvent.click(within(pane).getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(within(pane).queryByRole("alert")).toBeNull());
    expect(screen.getByLabelText<HTMLInputElement>("Workspace name").value).toBe("Home");
  });

  it("selects no section while searching, and a section picked then clears the search", async () => {
    await userEvent.type(await screen.findByRole("searchbox", { name: "Search settings" }), "path");
    expect(
      within(nav())
        .queryAllByRole("button")
        .filter((b) => b.getAttribute("aria-current") === "page"),
    ).toEqual([]);
    expect(screen.getByRole("switch", { name: "Fast path" })).toBeTruthy();
    await open(/^Merge/u);
    expect(screen.getByRole<HTMLInputElement>("searchbox").value).toBe("");
    expect(
      within(nav())
        .getByRole("button", { name: /^Merge/u })
        .getAttribute("aria-current"),
    ).toBe("page");
  });

  it("opens a search group's section at its row, the row's fold open", async () => {
    await userEvent.type(
      await screen.findByRole("searchbox", { name: "Search settings" }),
      "queued",
    );
    const results = screen.getByRole("region", { name: "Settings pane" });
    await userEvent.click(await within(results).findByRole("button", { name: "Vocabulary" }));
    const pane = await screen.findByRole("region", { name: "Vocabulary" });
    await waitFor(() =>
      expect(
        within(pane)
          .getByRole("button", { name: /^Task states,/u })
          .getAttribute("aria-expanded"),
      ).toBe("true"),
    );
    expect(document.activeElement).toBe(within(pane).getByLabelText("Task states · Queued, one"));
    expect(screen.getByRole<HTMLInputElement>("searchbox").value).toBe("");
  });

  it("folds a kind of term under its title, closed until opened", async () => {
    await open(/^Vocabulary/u);
    const pane = screen.getByRole("region", { name: "Vocabulary" });
    const fold = within(pane).getByRole("button", { name: /^Task states,/u });
    expect(fold.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(fold);
    expect(fold.getAttribute("aria-expanded")).toBe("true");
    expect(within(pane).getByLabelText("Task states · Queued, one")).toBeTruthy();
  });

  it("clears the search on Escape", async () => {
    const box = await screen.findByRole<HTMLInputElement>("searchbox", { name: "Search settings" });
    await userEvent.type(box, "path");
    await userEvent.keyboard("{Escape}");
    expect(box.value).toBe("");
    await waitFor(() => expect(queried).toEqual([""]));
  });

  it("lists the changed rows under Changed, and resets one there", async () => {
    await open(/^Changed/u);
    const pane = screen.getByRole("region", { name: "Settings pane" });
    expect(within(pane).getByRole("heading", { level: 2, name: "Changed" })).toBeTruthy();
    await userEvent.click(within(pane).getByRole("button", { name: "Reset Fast path" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: null, method: "DELETE", path: "/api/settings/merge.fast" },
      ]),
    );
  });

  it("folds a long note after its first sentence on a phone, and shows it whole on a desktop", async () => {
    const NOTE =
      "On: refused, always. Ask every time: refused until the user says yes to that pull request, which spends the yes.";
    const LONG = `${NOTE} Off: any pull request merges.`;
    cleanup();
    served = { ...SETTINGS, rows: [row({ id: "merge.admin", label: "Admin merge", note: LONG })] };
    stubMatchMedia(true);
    try {
      mount();
      await open(/^Merge/u);
      const item = (await screen.findByRole("switch")).closest("[data-setting]") as HTMLElement;
      expect(within(item).getByText("On: refused, always.")).toBeTruthy();
      const more = item.querySelector("details");
      expect(more?.querySelector("summary")?.textContent).toBe("More");
      expect(more?.textContent).toContain("Off: any pull request merges.");
      // The folded rest still describes the switch.
      const said = (screen.getByRole("switch").getAttribute("aria-describedby") ?? "")
        .split(" ")
        .map((id) => document.getElementById(id)?.textContent)
        .join(" ");
      expect(said).toBe(LONG);
    } finally {
      stubMatchMedia(false);
    }
    cleanup();
    mount();
    await open(/^Merge/u);
    const item = (await screen.findByRole("switch")).closest("[data-setting]") as HTMLElement;
    expect(within(item).getByText(LONG)).toBeTruthy();
    expect(item.querySelector("details")).toBeNull();
  });

  it("shows the list first on a phone, then one section with a way back", async () => {
    cleanup();
    stubMatchMedia(true);
    try {
      mount();
      await open(/^Merge/u);
      expect(screen.queryByRole("navigation", { name: "Settings sections" })).toBeNull();
      expect(await screen.findByRole("switch", { name: "Auto merge" })).toBeTruthy();
      expect(document.activeElement).toBe(
        screen.getByRole("heading", { name: "Merging and GitHub" }),
      );
      await userEvent.click(screen.getByRole("button", { name: "All settings" }));
      const menu = await screen.findByRole("navigation", { name: "Settings sections" });
      expect(document.activeElement).toBe(within(menu).getByRole("button", { name: /^Merge/u }));
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it.each(["Enter", "result button"] as const)(
    "focuses the selected setting rather than its section heading on a phone (%s)",
    async (via) => {
      cleanup();
      stubMatchMedia(true);
      try {
        mount();
        const search = await screen.findByRole("searchbox", { name: "Search settings" });
        await userEvent.type(search, "queued");
        const result = await screen.findByRole("button", { name: "Vocabulary" });
        if (via === "Enter") {
          await userEvent.keyboard("{Enter}");
        } else {
          await userEvent.click(result);
        }
        const pane = await screen.findByRole("region", { name: "Vocabulary" });
        await waitFor(() =>
          expect(document.activeElement).toBe(
            within(pane).getByLabelText("Task states · Queued, one"),
          ),
        );
      } finally {
        vi.unstubAllGlobals();
      }
    },
  );

  it("edits a term as its two words, storing the plural only when it is not the word and an s", async () => {
    await open(/^Vocabulary/u);
    await unfold("Task states");
    const several = screen.getByLabelText<HTMLInputElement>("Task states · Queued, several");
    expect(several.value).toBe("");
    expect(several.placeholder).toBe("queueds");
    await userEvent.type(several, "in the queue");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        {
          body: { value: "queued|in the queue" },
          method: "PUT",
          path: "/api/settings/vocab.state.ticket.queued",
        },
      ]),
    );
  });

  it("keeps a plural not stored derived when only the word changes", async () => {
    await open(/^Vocabulary/u);
    await unfold("Task states");
    const one = screen.getByLabelText<HTMLInputElement>("Task states · Queued, one");
    await userEvent.clear(one);
    await userEvent.type(one, "job");
    await userEvent.click(screen.getByRole("button", { name: "Save" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: { value: "job" }, method: "PUT", path: "/api/settings/vocab.state.ticket.queued" },
      ]),
    );
  });

  it("keeps every keystroke of the search while the URL lags behind", async () => {
    const box = await screen.findByRole<HTMLInputElement>("searchbox", { name: "Search settings" });
    await userEvent.type(box, "fast path");
    await waitFor(() => expect(box.value).toBe("fast path"));
    // The client lib stops before ES2024's `Promise.withResolvers`.
    await new Promise((done) => setTimeout(done, URL_LAG_MS * 2));
    expect(box.value).toBe("fast path");
  });

  it("shows Details only for a row whose environment says something, and never its id", async () => {
    await open(/^Panel/u);
    const details = screen.getAllByText("Details");
    expect(details).toHaveLength(1);
    const note = details[0]?.closest("details");
    expect(note?.textContent).toBe("DetailsWhile this is empty, $OVERLORD_MODEL applies.");
    expect(note?.closest("[data-setting]")?.getAttribute("data-setting")).toBe("model.agent.Ann");
    expect(screen.queryByText("workspace.name")).toBeNull();
  });

  it("writes a listed pick immediately and never saves typed search text", async () => {
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("combobox", { name: "Agent Ann" });
    await userEvent.click(field);
    await screen.findByText("mimic/one");
    const list = screen.getByRole("listbox");
    expect(list.textContent).toContain("mimic");
    expect(list.textContent).toContain("openrouter");
    // Each model by its name, its id beside it.
    expect(
      within(list)
        .getAllByRole("option")
        .map((o) => o.textContent?.replace(/\s+/gu, "")),
    ).toEqual(["Onemimic/one", "Twomimic/two", "Threeopenrouter/three"]);
    await userEvent.click(screen.getByRole("option", { name: "Three openrouter/three" }));
    // A pick writes at once, as a switch does: no Save to press.
    expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
    await waitFor(() =>
      expect(writes()).toEqual([
        {
          body: { model: "openrouter/three", thinking: null },
          method: "PUT",
          path: "/api/settings/model.agent.Ann/model",
        },
      ]),
    );
    calls = [];
    await userEvent.clear(field);
    await userEvent.type(field, "other/x:high{Enter}{Escape}{Tab}");
    expect(writes()).toEqual([]);
  });

  it("marks a forced-tool row's models whose provider cannot force a call, and no other row's", async () => {
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("combobox", { name: "Watchers: model" });
    await userEvent.click(field);
    await screen.findByText("mimic/two");
    const list = screen.getByRole("listbox");
    const marked = within(list)
      .getAllByRole("option")
      .filter((o) => o.textContent?.includes("validated after the call"));
    expect(marked).toHaveLength(1);
    expect(marked[0]?.textContent).toContain("mimic/two");
    await userEvent.keyboard("{Escape}");
    const ann = screen.getByRole<HTMLInputElement>("combobox", { name: "Agent Ann" });
    await userEvent.click(ann);
    const other = await screen.findAllByRole("listbox");
    expect(other.map((l) => l.textContent).join("")).not.toContain("validated after the call");
  });

  it("lists embedding models only and saves their exact ID without effort", async () => {
    cleanup();
    served = {
      ...SETTINGS,
      rows: [
        ...SETTINGS.rows,
        row({
          control: { k: "model" },
          default: "legacy-embedding",
          id: "memory.api-model",
          label: "Memory: API embedding model",
          section: "Panel",
          value: "legacy-embedding",
        }),
      ],
    };
    mount();
    await open(/^Panel/u);
    const model = screen.getByRole("combobox", { name: "Memory: API embedding model" });
    expect((model as HTMLInputElement).value).toBe("Legacy Embedding");
    await userEvent.click(model);
    const available = await screen.findByText("example-embed-v2");
    expect(within(screen.getByRole("listbox")).queryByText("mimic/one")).toBeNull();
    await userEvent.click(available);
    await waitFor(() =>
      expect(writes().at(-1)).toMatchObject({
        body: { model: "example-embed-v2", thinking: null },
        path: "/api/settings/memory.api-model/model",
      }),
    );
    await waitFor(() => expect(model).toHaveProperty("value", "Example Embed V2"));
    expect(
      within(model.closest("[data-setting]") as HTMLElement).getByText(
        "Not supported by this model",
      ),
    ).toBeTruthy();
  });

  it("uses the transport ladder and excludes models that cannot call the watcher's tool", async () => {
    cleanup();
    servedModels = {
      ...MODEL_LIST,
      efforts: { "mimic/two": ["auto", "off", "medium", "high"] },
      no_tools: ["openrouter/three"],
      thinking: { "mimic/two": ["medium", "high"] },
    };
    mount();
    await open(/^Panel/u);
    const model = screen.getByRole("combobox", { name: "Watchers: model" });
    await userEvent.click(model);
    await screen.findByText("mimic/two");
    expect(within(screen.getByRole("listbox")).queryByText("openrouter/three")).toBeNull();
    await userEvent.keyboard("{Escape}");
    const row = model.closest("[data-setting]") as HTMLElement;
    await userEvent.click(within(row).getByRole("combobox", { name: "Effort" }));
    const menu = await screen.findByRole("listbox");
    expect(within(menu).queryByRole("option", { name: "auto" })).toBeNull();
    expect(within(menu).queryByRole("option", { name: "off" })).toBeNull();
    await userEvent.click(within(menu).getByRole("option", { name: "high" }));
    await waitFor(() =>
      expect(writes().at(-1)).toEqual({
        body: { model: "mimic/two", thinking: "high" },
        method: "PUT",
        path: "/api/settings/watchers.model/model",
      }),
    );
  });

  it.each(["no_tools", "no_messages"] as const)(
    "keeps a literal excluded by %s unavailable and prevents reusing its ID as an effort",
    async (filter) => {
      cleanup();
      const base = "mimic/two";
      const literal = `${base}:high`;
      served = {
        ...SETTINGS,
        rows: SETTINGS.rows.map((r) => (r.id === "watchers.model" ? { ...r, value: literal } : r)),
      };
      servedModels = {
        ...MODEL_LIST,
        models: [...MODEL_LIST.models, literal],
        [filter]: [literal],
        thinking: { [base]: ["low", "high"] },
      };
      mount();
      await open(/^Panel/u);
      const model = screen.getByRole("combobox", { name: "Watchers: model" });
      const rowScope = within(model.closest("[data-setting]") as HTMLElement);
      expect(model).toHaveProperty("title", literal);
      expect(
        rowScope.getByText(`Saved model “${literal}” is unavailable here. Search to replace it.`),
      ).toBeTruthy();
      expect(rowScope.queryByRole("combobox", { name: "Effort" })).toBeNull();

      await userEvent.click(model);
      const list = await screen.findByRole("listbox");
      expect(within(list).queryByText(literal)).toBeNull();
      await userEvent.click(within(list).getByText(base));
      await waitFor(() => expect(writes().at(-1)?.body).toEqual({ model: base, thinking: null }));
      const effort = await rowScope.findByRole("combobox", { name: "Effort" });
      await waitFor(() => expect(effort).toHaveProperty("disabled", false));
      await userEvent.click(effort);
      expect(
        (
          await screen.findByRole("option", { name: "high (conflicts with a model ID)" })
        ).getAttribute("aria-disabled"),
      ).toBe("true");
      expect(screen.getByRole("option", { name: "low" }).getAttribute("aria-disabled")).not.toBe(
        "true",
      );
    },
  );

  it("writes and reloads a fallback effort even if its encoded value is also a literal", async () => {
    cleanup();
    const base = "mimic/two";
    const literal = `${base}:high`;
    served = {
      ...SETTINGS,
      modelChoices: { "model.fallback": { model: base, thinking: null } },
      rows: SETTINGS.rows.map((r) => (r.id === "model.fallback" ? { ...r, value: base } : r)),
    };
    servedModels = {
      ...MODEL_LIST,
      models: [...MODEL_LIST.models, literal],
      efforts: { [base]: ["high"] },
    };
    mount();
    await open(/^Panel/u);
    const model = screen.getByRole("combobox", { name: "Fallback model" });
    const rowScope = within(model.closest("[data-setting]") as HTMLElement);
    await userEvent.click(rowScope.getByRole("combobox", { name: "Effort" }));
    await userEvent.click(await screen.findByRole("option", { name: "high" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        {
          body: { model: base, thinking: "high" },
          method: "PUT",
          path: "/api/settings/model.fallback/model",
        },
      ]),
    );

    cleanup();
    mount();
    await open(/^Panel/u);
    const reloaded = screen.getByRole("combobox", { name: "Fallback model" });
    expect(reloaded).toHaveProperty("title", base);
    expect(
      within(reloaded.closest("[data-setting]") as HTMLElement).getByRole("combobox", {
        name: "Effort",
      }).textContent,
    ).toContain("high");
  });

  const terra = "openai-codex/gpt-6.1-terra";
  const alpha = "openrouter/alpha";
  const batch = `${alpha}:batch`;
  const mimic = "mimic/one";
  const levels = { [alpha]: ["high"], [mimic]: ["high"], "mimic/two": ["high"] };
  it.each([
    { from: batch, next: terra, expected: terra, efforts: { ...levels, [terra]: ["high"] } },
    {
      from: `${alpha}:high`,
      literal: `${alpha}:high`,
      next: terra,
      expected: terra,
      efforts: { ...levels, [terra]: ["high"] },
    },
    {
      from: `${alpha}:high`,
      next: terra,
      expected: `${terra}:high`,
      efforts: { ...levels, [terra]: ["high"] },
    },
    {
      from: `${alpha}:high`,
      next: terra,
      expected: terra,
      efforts: { ...levels, [terra]: ["low"] },
      confirm: true,
    },
    {
      from: `${alpha}:high`,
      next: terra,
      expected: terra,
      efforts: { ...levels, [terra]: [] },
      confirm: true,
    },
    { from: `${alpha}:high`, next: terra, expected: terra, efforts: levels, confirm: true },
    { from: `${alpha}:high`, next: terra, expected: terra, confirm: true },
    {
      from: `${alpha}:high`,
      literal: `${terra}:high`,
      next: terra,
      expected: terra,
      efforts: { ...levels, [terra]: ["high"] },
      confirm: true,
    },
    { from: `${alpha}:high`, next: mimic, expected: `${mimic}:high`, efforts: levels },
    { from: "mimic/two:high", next: mimic, expected: `${mimic}:high`, efforts: levels },
    { from: "", next: mimic, expected: mimic, efforts: levels },
  ])("picks $next from '$from' and sends only '$expected'", async (scenario) => {
    served = {
      ...SETTINGS,
      rows: SETTINGS.rows.map((r) =>
        r.id === "watchers.model" ? { ...r, default: "mimic/two", value: scenario.from } : r,
      ),
    };
    servedModels = {
      ...MODEL_LIST,
      models: [
        ...MODEL_LIST.models,
        alpha,
        batch,
        terra,
        ...(scenario.literal === undefined ? [] : [scenario.literal]),
      ],
      thinking: scenario.efforts ?? {},
    };
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("combobox", { name: "Watchers: model" });
    if (scenario.from === "") {
      expect(field.value).toBe("Default: Two");
    }
    await userEvent.click(field);
    const list = await screen.findByRole("listbox");
    await userEvent.click(await within(list).findByText(scenario.next));
    if (scenario.confirm) {
      expect(writes()).toEqual([]);
      await userEvent.click(screen.getByRole("button", { name: "Switch without effort override" }));
    }
    await waitFor(() =>
      expect(writes()).toEqual([
        {
          body: {
            model: scenario.next,
            thinking: scenario.expected === scenario.next ? null : "high",
          },
          method: "PUT",
          path: "/api/settings/watchers.model/model",
        },
      ]),
    );
  });

  it("resets a custom watcher model only by explicitly picking its default", async () => {
    served = {
      ...SETTINGS,
      rows: SETTINGS.rows.map((r) =>
        r.id === "watchers.model" ? { ...r, default: "mimic/two", value: terra } : r,
      ),
    };
    await open(/^Panel/u);
    const field = screen.getByRole<HTMLInputElement>("combobox", { name: "Watchers: model" });
    await userEvent.click(field);
    await userEvent.click(await screen.findByRole("option", { name: "Default: Two" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: null, method: "DELETE", path: "/api/settings/watchers.model" },
      ]),
    );
  });

  it("names both a selected model and an inherited model, and does not reset on clearing search", async () => {
    await open(/^Panel/u);
    const ann = screen.getByRole<HTMLInputElement>("combobox", { name: "Agent Ann" });
    expect(ann.value).toBe("One");
    const bob = screen.getByRole<HTMLInputElement>("combobox", { name: "Agent Bob" });
    await vi.waitFor(() =>
      expect(bob.value).toBe("Uses the main session's model (Claude Opus 5.5)"),
    );
    const footprint = screen.getByRole<HTMLInputElement>("combobox", { name: "Footprint model" });
    await userEvent.clear(footprint);
    await userEvent.type(footprint, "{Escape}");
    expect(writes()).toEqual([]);
  });

  it("on Enter in the search, opens the first result's section at its row and clears the search", async () => {
    const box = await screen.findByRole<HTMLInputElement>("searchbox", { name: "Search settings" });
    await userEvent.type(box, "Fast path");
    await screen.findByRole("switch", { name: "Fast path" });
    await userEvent.keyboard("{Enter}");
    const pane = await screen.findByRole("region", { name: "Merging and GitHub" });
    await waitFor(() =>
      expect(document.activeElement).toBe(within(pane).getByRole("switch", { name: "Fast path" })),
    );
    expect(box.value).toBe("");
  });

  it("says when no setting matches the search, and Clear the search empties it", async () => {
    const box = await screen.findByRole<HTMLInputElement>("searchbox", { name: "Search settings" });
    await userEvent.type(box, "zzzz");
    expect(await screen.findAllByText("No setting matches “zzzz”.")).not.toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Clear the search" }));
    expect(box.value).toBe("");
    expect(screen.queryByText(/No setting matches/u)).toBeNull();
  });

  it("focuses the search on /", async () => {
    await open(/^Merge/u);
    const box = screen.getByRole("searchbox", { name: "Search settings" });
    expect(document.activeElement).not.toBe(box);
    await userEvent.keyboard("/");
    expect(document.activeElement).toBe(box);
    expect((box as HTMLInputElement).value).toBe("");
  });

  it("removes a listed scout only after its confirm, which says a running one is turned off first", async () => {
    await open(/^Integrations/u);
    await userEvent.click(await screen.findByRole("button", { name: "Remove Scout for Slack" }));
    expect(
      (await screen.findByText(/^It is on: Remove turns it off first/u)).textContent,
    ).toContain("takes it off the list");
    expect(writes()).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Turn off and remove" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: null, method: "POST", path: "/api/settings/scout.source.slack/remove" },
      ]),
    );
    calls = [];
    await userEvent.click(screen.getByRole("button", { name: "Remove Scout for Gmail (work)" }));
    expect(await screen.findByText(/^It comes off the list\./u)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(writes()).toEqual([]);
  });

  it("shows why a refused removal failed in the row, and its Dismiss clears it", async () => {
    await open(/^Integrations/u);
    refusal = "the scout is still scanning";
    await userEvent.click(
      await screen.findByRole("button", { name: "Remove Scout for Gmail (work)" }),
    );
    await userEvent.click(await screen.findByRole("button", { name: "Remove" }));
    const row = (await screen.findByRole("alert")).closest("li");
    expect(row?.getAttribute("data-setting")).toBe("scout.source.gmail-work");
    expect(within(row ?? document.body).getByRole("alert").textContent).toBe(
      "Not savedthe scout is still scanning",
    );
    await userEvent.click(
      within(row ?? document.body).getByRole("button", { name: "Dismiss the error" }),
    );
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("writes the option picked from a choice, and nothing for the one it already holds", async () => {
    await open(/^Merge/u);
    const pick = async (option: string) => {
      await userEvent.click(screen.getByRole("combobox", { name: "Fast merge method" }));
      await userEvent.click(await screen.findByRole("option", { name: option }));
    };
    await pick("squash");
    await new Promise((done) => setTimeout(done, URL_LAG_MS));
    expect(writes()).toEqual([]);
    await pick("merge");
    await waitFor(() =>
      expect(writes()).toEqual([
        {
          body: { value: "merge" },
          method: "PUT",
          path: "/api/settings/merge.fast-method",
        },
      ]),
    );
  });

  it("asks which option a direct choice is set to, and writes it on the button that says so", async () => {
    await open(/^Merge/u);
    await userEvent.click(screen.getByRole("combobox", { name: "Squash policy" }));
    await userEvent.click(await screen.findByRole("option", { name: /^Squash and merge/u }));
    expect(await screen.findByText("Set it to Squash and merge?")).toBeTruthy();
    expect(writes()).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Set" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: { value: "squash" }, method: "PUT", path: "/api/settings/merge.default-method" },
      ]),
    );
    // The list it was asked from is gone: focus comes back to the row's control, not to the page.
    await waitFor(() =>
      expect(document.activeElement).toBe(screen.getByRole("combobox", { name: "Squash policy" })),
    );
  });

  it("asks before a direct row goes back to its default, naming that default", async () => {
    await open(/^Merge/u);
    await userEvent.click(screen.getByRole("button", { name: "Reset Squash policy" }));
    expect(await screen.findByText("Reset it to its default (Squash and merge)?")).toBeTruthy();
    expect(writes()).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Reset" }));
    await waitFor(() =>
      expect(writes()).toEqual([
        { body: null, method: "DELETE", path: "/api/settings/merge.default-method" },
      ]),
    );
  });

  it("hands the URL no search typed just before the page is left", async () => {
    // One synchronous change, so no slow frame can let the settle delay run out before the page is left.
    fireEvent.change(await screen.findByRole("searchbox", { name: "Search settings" }), {
      target: { value: "l" },
    });
    cleanup();
    await new Promise((done) => setTimeout(done, SETTLE_MS * 2));
    expect(queried).toEqual([]);
  });
});

describe("the tones a settings page paints", () => {
  /** Elements outside a callout and a button whose own classes paint text, a fill or a border warn or danger. */
  const toned = (): string[] =>
    [...document.body.querySelectorAll<HTMLElement>("[class]")]
      .filter((el) => el.closest("[data-callout], button") === null)
      .filter((el) =>
        (el.getAttribute("class") ?? "")
          .split(/\s+/u)
          .some((c) => /^(text|bg|border)-(warn|destructive|danger)/u.test(c)),
      )
      .map((el) => el.outerHTML.slice(0, 160));

  it("paints nothing yellow or red outside a callout on any section, and draws warnings and refusals as callouts", async () => {
    cleanup();
    served = {
      ...SETTINGS,
      rows: SETTINGS.rows.map((r) =>
        r.id === "vigie.url"
          ? { ...r, warning: "Vigie does not answer" }
          : r.id === "merge.auto"
            ? { ...r, warning: "A merge here deploys, with no one to stop it" }
            : r,
      ),
    };
    mount();
    const count = within(await screen.findByRole("navigation", { name: "Settings sections" }))
      .getAllByRole("button")
      .filter((b) => b.dataset.section !== undefined).length;
    expect(count).toBeGreaterThanOrEqual(3);
    for (let i = 0; i < count; i++) {
      const entries = within(nav())
        .getAllByRole("button")
        .filter((b) => b.dataset.section !== undefined);
      const entry = entries[i];
      if (entry === undefined) {
        throw new Error(`section ${i} is gone`);
      }
      await userEvent.click(entry);
      // The page settles its URL on a timer: the next click waits until this section is the open one.
      await waitFor(() => expect(entry.getAttribute("aria-current")).toBe("page"));
      expect(toned(), entry.dataset.section).toEqual([]);
    }
    await open(/^Integrations/u);
    const note = (await screen.findByText("Vigie does not answer.")).closest("[data-callout]");
    expect(note?.getAttribute("data-callout")).toBe("note");
    expect(note?.textContent).toBe("ImportantVigie does not answer.");
    await open(/^Merge/u);
    await waitFor(() => expect(screen.getByRole("switch", { name: "Auto merge" })).toBeTruthy());
    refusal = "only the user turns this on";
    await userEvent.click(await screen.findByRole("switch", { name: "Auto merge" }));
    expect((await screen.findByRole("alert")).dataset.callout).toBe("fault");
    expect(toned()).toEqual([]);
  });
});
