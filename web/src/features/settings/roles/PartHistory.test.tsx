import type { PartV1, Profile, RevisionsV1 } from "@overlord/api/client/types.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import { blastOf, PART_TEXTS, WORKER_REVISIONS } from "@overlord/api/testing/roles";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PartEditor, type Readers } from "./PartEditor";

const PROJECT = "/test/workspace";

const TITLES: Readonly<Partial<Record<Profile, string>>> = {
  documentalist: "Documentalist",
  lead: "Main session",
  orchestrator: "Orchestrator",
  reviewer: "Reviewer",
  sweeper: "Sweeper",
  worker: "Worker",
};

const common = PART_TEXTS.common as PartV1;

/** The common prompt after two saves: rule `voice` was reworded, then the header written. */
const COMMON: PartV1 = {
  ...common,
  header: { ...(common.header as NonNullable<PartV1["header"]>), edited: true, template: "Hello." },
  part: { ...common.part, edited: true, revision: 2 },
};

const COMMON_REVISIONS: RevisionsV1 = {
  part: "common",
  revisions: [
    {
      body: null,
      by: "user",
      footer: "",
      header: "",
      note: "voice in fewer words",
      rev: 1,
      rules: common.rules,
      source: "",
      ts: 1_796_000_000,
    },
    {
      body: null,
      by: "user",
      footer: "",
      header: "Hello.",
      note: null,
      rev: 2,
      rules: common.rules,
      source: "",
      ts: 1_796_003_600,
    },
  ],
};

let calls: Call[];

const writes = () => calls.filter((c) => c.method !== "GET" && !c.path.endsWith("/preview"));
const previews = () => calls.filter((c) => c.path.endsWith("/preview"));

function show(part: PartV1, readers: Readers) {
  render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <PartEditor id={part.part.id} off={[]} project={PROJECT} readers={readers} />
    </QueryClientProvider>,
  );
}

const worker: Readers = {
  fork: null,
  roles: ["worker"],
  sessions: 3,
  shared: false,
  titles: TITLES,
};

beforeEach(() => {
  calls = serve({
    "DELETE /api/parts/:id/rules/:rule": ({ params }) => ({
      briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
      part: params.id,
      revision: 4,
    }),
    "GET /api/parts/:id": ({ params }) =>
      params.id === "common" ? COMMON : PART_TEXTS[params.id ?? ""],
    "GET /api/parts/:id/revisions": ({ params }) =>
      params.id === "common" ? COMMON_REVISIONS : WORKER_REVISIONS,
    "POST /api/parts/:id/preview": ({ params }) => blastOf(params.id ?? "", "ticket"),
    "POST /api/parts/:id/reset": ({ params }) => ({
      briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
      part: params.id,
      revision: 4,
    }),
    "POST /api/parts/:id/restore": ({ params }) => ({
      briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
      part: params.id,
      revision: 4,
    }),
    "POST /api/parts/:id/rules/:rule/restore": ({ params }) => ({
      briefs: { changed: true, error: null, pane_gone: [], pending: [], rebriefed: [], version: 4 },
      part: params.id,
      revision: 4,
    }),
  });
});

async function openHistory(title: string): Promise<HTMLElement> {
  await userEvent.click(await screen.findByRole("button", { name: `${title} history` }));
  return screen.findByRole("region", { name: `History of ${title}` });
}

describe("a part's history", () => {
  it("lists the saves newest first with who made each, its note and what it changed", async () => {
    show(PART_TEXTS.worker as PartV1, worker);
    expect(await screen.findByText("Revision 3")).toBeTruthy();
    const history = await openHistory("Worker");
    const saves = await within(history).findByRole("list", { name: "Saves of Worker" });
    const rows = within(saves).getAllByRole("button");
    expect(rows).toHaveLength(3);
    expect(rows[0]?.textContent).toContain("Revision 3current");
    expect(rows[0]?.textContent).toContain("ticket edited · follow-ups switched off");
    expect(rows[1]?.textContent).toContain("Notes are part of the task");
    expect(rows[2]?.textContent).toContain("migration");
    expect(rows[2]?.textContent).toContain("first save");
    expect(within(history).getByText("3 saves")).toBeTruthy();
  });

  it("shows the save before now against the text now, and restores it through the confirm", async () => {
    show(PART_TEXTS.worker as PartV1, worker);
    const history = await openHistory("Worker");
    const saves = await within(history).findByRole("list", { name: "Saves of Worker" });
    expect(within(saves).getAllByRole("button")[1]?.getAttribute("aria-pressed")).toBe("true");
    const diff = within(history).getByRole("region", { name: "Revision 2 against now" });
    expect([...diff.querySelectorAll("[data-diff=removed]")].map((l) => l.textContent)).toEqual([
      "−Then: Do your task fully, and keep notes.",
    ]);
    expect([...diff.querySelectorAll("[data-diff=added]")].map((l) => l.textContent)).toEqual([
      "+Now: Do your task fully, and keep its notes current.",
      "+Now: (switched off)",
    ]);
    await userEvent.click(within(history).getByRole("button", { name: "Restore revision 2" }));
    const dialog = await screen.findByRole("dialog", { name: "Restore “Worker” to revision 2?" });
    expect(previews()[0]?.body).toEqual({ change: { op: "restore", rev: 2 } });
    expect(writes()).toEqual([]);
    await userEvent.click(within(dialog).getByRole("button", { name: "Restore for 1 role" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { confirm: { roles: ["worker"] }, rev: 2 },
      method: "POST",
      path: "/api/parts/worker/restore",
    });
  });

  it("says the newest save is the text now and offers no restore of it", async () => {
    show(PART_TEXTS.worker as PartV1, worker);
    const history = await openHistory("Worker");
    const saves = await within(history).findByRole("list", { name: "Saves of Worker" });
    await userEvent.click(within(saves).getAllByRole("button")[0] as HTMLElement);
    expect(within(history).getByText("Revision 3 is the text as it reads now.")).toBeTruthy();
    expect(within(history).queryByRole("button", { name: /^Restore/u })).toBeNull();
  });

  it("resets a shipped part the workspace edited to its shipped text", async () => {
    show(PART_TEXTS.worker as PartV1, worker);
    const history = await openHistory("Worker");
    await userEvent.click(within(history).getByRole("button", { name: "Reset to shipped" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Reset “Worker” to its shipped text?",
    });
    expect(previews()[0]?.body).toEqual({ change: { op: "reset" } });
    await userEvent.click(within(dialog).getByRole("button", { name: "Reset for 1 role" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({ method: "POST", path: "/api/parts/worker/reset" });
  });

  it("restores a shared part only through the confirm that names every role and session it reaches", async () => {
    show(COMMON, { ...worker, roles: Object.keys(TITLES) as Profile[], sessions: 8, shared: true });
    const history = await openHistory("Common prompt");
    await userEvent.click(
      await within(history).findByRole("button", { name: "Restore revision 1" }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Restore “Common prompt” to revision 1?",
    });
    expect(within(dialog).getByText(/Main session · Worker · Documentalist/u)).toBeTruthy();
    expect(within(dialog).getByText("Told now: Ada, Ann")).toBeTruthy();
    await userEvent.type(within(dialog).getByRole("textbox"), "the header was a test");
    await userEvent.click(within(dialog).getByRole("button", { name: "Restore for 6 roles" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { note: "the header was a test", rev: 1 },
      path: "/api/parts/common/restore",
    });
  });

  it("ages each save's time as the clock moves", async () => {
    vi.useFakeTimers({ now: (1_796_003_600 + 3_600) * 1000, shouldAdvanceTime: true });
    try {
      show(COMMON, worker);
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
      await user.click(await screen.findByRole("button", { name: "Common prompt history" }));
      const history = await screen.findByRole("region", { name: "History of Common prompt" });
      const saves = await within(history).findByRole("list", { name: "Saves of Common prompt" });
      expect(saves.querySelector("time")?.textContent).toMatch(/1/u);
      act(() => void vi.advanceTimersByTime(3_600_000));
      expect(saves.querySelector("time")?.textContent).toMatch(/2/u);
    } finally {
      vi.useRealTimers();
    }
  });

  it("offers no history for a part never saved", async () => {
    show(PART_TEXTS["delivery-basics"] as PartV1, { ...worker, shared: true });
    expect(await screen.findByRole("list", { name: "Rules of Delivery basics" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: / history$/u })).toBeNull();
  });
});

describe("a rule's history", () => {
  it("lists the saves that changed the rule and restores the rule alone to one of them", async () => {
    show(PART_TEXTS.worker as PartV1, worker);
    await userEvent.click(await screen.findByRole("button", { name: "Rule ticket history" }));
    const history = await screen.findByRole("region", { name: "History of rule ticket" });
    const saves = await within(history).findByRole("list", { name: "Saves of rule ticket" });
    expect(
      within(saves)
        .getAllByRole("button")
        .map((b) => b.textContent?.slice(0, 10)),
    ).toEqual(["Revision 3", "Revision 2"]);
    await userEvent.click(within(saves).getAllByRole("button")[1] as HTMLElement);
    const diff = within(history).getByRole("region", { name: "Revision 2 against now" });
    expect(diff.querySelectorAll("[data-diff=removed]")).toHaveLength(1);
    await userEvent.click(within(history).getByRole("button", { name: "Restore revision 2" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Restore rule ticket of “Worker” to revision 2?",
    });
    expect(previews()[0]?.body).toEqual({ change: { op: "restoreRule", rev: 2, rule: "ticket" } });
    await userEvent.click(within(dialog).getByRole("button", { name: "Restore for 1 role" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      body: { rev: 2 },
      method: "POST",
      path: "/api/parts/worker/rules/ticket/restore",
    });
  });

  it("offers History on the rules a save changed only, and Reset to shipped on an edited shipped rule only", async () => {
    show(PART_TEXTS.worker as PartV1, worker);
    await userEvent.click(await screen.findByRole("button", { name: "Rule red-ci history" }));
    expect(screen.queryByRole("button", { name: "Rule ask history" })).toBeNull();
    const own = await screen.findByRole("region", { name: "History of rule red-ci" });
    expect(await within(own).findByText("Revision 1")).toBeTruthy();
    expect(within(own).queryByRole("button", { name: "Reset to shipped" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Rule ticket history" }));
    const ticket = await screen.findByRole("region", { name: "History of rule ticket" });
    await userEvent.click(within(ticket).getByRole("button", { name: "Reset to shipped" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Reset rule ticket of “Worker” to its shipped text?",
    });
    await userEvent.click(within(dialog).getByRole("button", { name: "Reset for 1 role" }));
    await vi.waitFor(() => expect(writes()).toHaveLength(1));
    expect(writes()[0]).toMatchObject({
      method: "DELETE",
      path: "/api/parts/worker/rules/ticket",
    });
  });
});
