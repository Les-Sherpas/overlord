import type { Skill } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { MARKETPLACES_VIEW } from "@overlord/api/testing/plugins";
import { Announce } from "@overlord/core/settings/announce";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import { Skills } from "./Skills";

let skills: Skill[] = [];
let readFails = false;
let heldWrite: Promise<Response> | undefined;
let dropped: { workspace: string; setting: string; entry: string }[] = [];
let calls: Call[] = [];
let announced: Mock<(text: string) => void>;
let onSection: Mock<(id: string) => void>;

function mount() {
  announced = vi.fn();
  onSection = vi.fn();
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <Announce.Provider value={announced}>
        <Skills onSection={onSection} />
      </Announce.Provider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  readFails = false;
  heldWrite = undefined;
  dropped = [];
  skills = [
    { description: "Ship a feature", enabled: true, name: "feature", source: "agent-skills" },
    { description: "Fix a bug", enabled: true, name: "bugfix", source: "agent-skills" },
    {
      description: "Installed with npx",
      enabled: true,
      name: "npx-only",
      source: "~/.agents/skills",
    },
    { description: "Fix lint", enabled: true, name: "lint-fix", source: null },
  ];
  calls = serve({
    "GET /api/skills": () =>
      readFails ? Response.json({ error: "skills unreadable" }, { status: 500 }) : { skills },
    "GET /api/skills/dropped-entries": () => ({ entries: dropped }),
    "DELETE /api/skills/dropped-entries": () => {
      dropped = [];
      return { entries: [] };
    },
    "POST /api/skills/enabled": ({ body }) => {
      if (heldWrite !== undefined) {
        return heldWrite;
      }
      const { names, enabled } = body as { names: string[]; enabled: boolean };
      skills = skills.map((s) => (names.includes(s.name) ? { ...s, enabled } : s));
      return { names, enabled };
    },
  });
});

afterEach(cleanup);

async function item(name: string): Promise<HTMLElement> {
  const li = (await screen.findByText(name)).closest("li");
  if (li === null) {
    throw new Error(`${name} is in no list item`);
  }
  return li;
}

describe("the Skills section", () => {
  it("names each dropped role skill entry and forgets them once dismissed", async () => {
    dropped = [{ entry: "-@old", setting: "sessions.skills.worker", workspace: "/w" }];
    mount();
    const list = await screen.findByRole("list", { name: "Dropped skill entries" });
    expect(within(list).getByText("-@old")).toBeTruthy();
    expect(within(list).getByText("sessions.skills.worker")).toBeTruthy();
    await userEvent.click(
      screen.getByRole("button", { name: "Dismiss the dropped skill entries" }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("list", { name: "Dropped skill entries" })).toBeNull(),
    );
  });

  it("lists every skill with where it comes from, and has no add, remove or source form", async () => {
    mount();
    expect(within(await item("feature")).getByText("agent-skills")).toBeTruthy();
    expect(within(await item("npx-only")).getByText("~/.agents/skills")).toBeTruthy();
    expect(within(await item("lint-fix")).getByText("Built in")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Add|Remove|Refresh/u })).toBeNull();
    expect(screen.queryByRole("textbox", { name: /SKILL|Repository|Name/u })).toBeNull();
    expect(screen.getByText(/npx skills add/u)).toBeTruthy();
  });

  it("turns a skill off and on, built-in ones included", async () => {
    mount();
    const feature = await item("feature");
    const toggle = within(feature).getByRole("switch", { name: "feature on" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    await userEvent.click(toggle);
    await waitFor(() =>
      expect(
        within(feature).getByRole("switch", { name: "feature on" }).getAttribute("aria-checked"),
      ).toBe("false"),
    );
    expect(calls.filter((c) => c.path === "/api/skills/enabled")).toEqual([
      expect.objectContaining({ body: { enabled: false, names: ["feature"] } }),
    ]);
    await userEvent.click(
      within(await item("lint-fix")).getByRole("switch", { name: "lint-fix on" }),
    );
    await waitFor(() =>
      expect(calls.filter((c) => c.path === "/api/skills/enabled").at(-1)?.body).toEqual({
        enabled: false,
        names: ["lint-fix"],
      }),
    );
  });

  it("filters by words, and All off turns off only the shown skills", async () => {
    mount();
    await item("feature");
    await userEvent.type(screen.getByLabelText("Filter skills"), "fix");
    await waitFor(() => expect(screen.queryByText("feature")).toBeNull());
    await userEvent.click(screen.getByRole("button", { name: /Turn off the 2 shown/u }));
    await waitFor(() =>
      expect(calls.filter((c) => c.path === "/api/skills/enabled")).toEqual([
        expect.objectContaining({ body: { enabled: false, names: ["bugfix", "lint-fix"] } }),
      ]),
    );
    await userEvent.clear(screen.getByLabelText("Filter skills"));
    await userEvent.type(screen.getByLabelText("Filter skills"), "zzz");
    expect(await screen.findByText("No skill matches the filter.")).toBeTruthy();
  });

  it("blocks both bulk actions and the row switches during a write, then restores the list on refusal", async () => {
    let refuse: (response: Response) => void = () => undefined;
    // The web lib targets ES2023, before Promise.withResolvers.
    heldWrite = new Promise((resolve) => {
      refuse = resolve;
    });
    mount();
    const feature = await item("feature");
    const toggle = within(feature).getByRole("switch", { name: "feature on" });
    const allOff = screen.getByRole<HTMLButtonElement>("button", { name: /Turn off the 4 shown/u });
    try {
      act(() => {
        allOff.click();
        allOff.click();
      });
      await waitFor(() => expect(toggle.getAttribute("aria-checked")).toBe("false"));
      const allOn = screen.getByRole("button", { name: /Turn on the 4 shown/u });
      expect(allOn).toHaveProperty("disabled", true);
      expect(allOff).toHaveProperty("disabled", true);
      expect(toggle.getAttribute("aria-disabled")).toBe("true");
      await userEvent.click(allOn);
    } finally {
      heldWrite = undefined;
      refuse(Response.json({ error: "Skill write refused" }, { status: 500 }));
    }

    expect((await screen.findByRole("alert")).textContent).toContain("Skill write refused");
    await waitFor(() => expect(allOff).toHaveProperty("disabled", false));
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    expect(announced).not.toHaveBeenCalled();
    expect(calls.filter((c) => c.path === "/api/skills/enabled").map((c) => c.body)).toEqual([
      { enabled: false, names: ["feature", "bugfix", "npx-only", "lint-fix"] },
    ]);

    await userEvent.click(allOff);
    await waitFor(() =>
      expect(announced).toHaveBeenCalledWith(
        "Turned off 4 skills. Sessions started from now on do without them.",
      ),
    );
    const allOn = screen.getByRole("button", { name: /Turn on the 4 shown/u });
    await waitFor(() => expect(allOn).toHaveProperty("disabled", false));
  });

  it("says so when there is no skill and when the list cannot be read", async () => {
    skills = [];
    mount();
    expect(await screen.findByText(/No skill yet/u)).toBeTruthy();
    cleanup();
    readFails = true;
    mount();
    expect((await screen.findByRole("alert")).textContent).toMatch(/unreadable/u);
  });
});

describe("Settings → Skills' marketplaces", () => {
  it("lists no marketplace, and links to Marketplaces with how many the skills come from", async () => {
    calls = serve({
      "GET /api/skills": () => ({ skills }),
      "GET /api/skills/dropped-entries": () => ({ entries: [] }),
      "GET /api/plugins/marketplaces": () => ({
        ...MARKETPLACES_VIEW,
        marketplaces: [
          ...MARKETPLACES_VIEW.marketplaces,
          {
            name: "agent-skills",
            overlord: false,
            plugins: [],
            source: "acme-labs/agent-skills",
            takes_token: true,
            token: null,
          },
        ],
      }),
    });
    mount();
    expect(await screen.findByText("From 1 marketplace")).toBeTruthy();
    expect(screen.queryByRole("list", { name: "Marketplaces" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Manage marketplaces" }));
    expect(onSection).toHaveBeenCalledWith("integrations");
  });
});
