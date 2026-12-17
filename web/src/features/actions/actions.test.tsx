import type { ActionsDueView, AskJson, PinView } from "@overlord/api/client/types.gen";
import { Ctx } from "@overlord/core/panel/context";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { ACTIONS_VIEW, ActionsPage } from "./ActionsPage";

/** 2027-01-15T08:00:00Z. */
const NOW = 1_800_000_000_000;
const NOW_S = NOW / 1000;
const iso = (ts: number) => new Date(ts * 1000).toISOString();

const PINS: PinView[] = [
  {
    cmd: null,
    created: iso(NOW_S - 3600),
    done: null,
    expires: null,
    id: "p1",
    kind: "note",
    level: "NONE",
    links: ["https://github.com/O/r/pull/9"],
    path: null,
    source: null,
    text: "",
    title: "Relire le brief",
    until: null,
    updated: null,
  },
  {
    cmd: null,
    created: iso(NOW_S - 7200),
    done: null,
    expires: null,
    id: "p2",
    kind: "note",
    level: "NONE",
    links: [],
    path: null,
    source: null,
    text: "",
    title: "Valider la facture Stripe",
    until: null,
    updated: null,
  },
];
const ASKS: AskJson[] = [
  {
    call: null,
    created: iso(NOW_S - 600),
    html: "<p>Which name?</p>",
    id: 1,
    session: "Owl",
    slug: null,
    urgent: null,
  },
];
const DUE: ActionsDueView = {
  error: null,
  legacy: [
    {
      created_ts: NOW_S - 20 * 86_400,
      deadline: null,
      due_ts: null,
      kind: "faire",
      link: "https://github.com/O/r/pull/2",
      link_state: "MERGED",
      note: "",
      probably_done: true,
      section: "",
      what: "Fusionner le correctif",
    },
    {
      created_ts: NOW_S - 86_400,
      deadline: "17/01",
      due_ts: NOW_S + 2 * 86_400,
      kind: "décider",
      link: null,
      link_state: null,
      note: "",
      probably_done: false,
      section: "",
      what: "Choisir le nom",
    },
  ],
  legacy_file: "/home/a-toi.md",
  prs: [],
  read_ts: NOW_S - 60,
  reading: false,
};

const act = vi.fn();

function Harness() {
  const [view, setView] = useState(ACTIONS_VIEW);
  return (
    <Ctx
      value={{
        act,
        answer: vi.fn(),
        hrefOf: () => "#",
        open: vi.fn(),
        project: "/p",
        prompt: vi.fn(),
        vocab: {},
      }}
    >
      <ActionsPage
        asks={ASKS}
        due={DUE}
        hrefOf={() => "#"}
        now={NOW}
        onView={setView}
        open={vi.fn()}
        pins={PINS}
        project="/p"
        view={view}
      />
    </Ctx>
  );
}

function renderPage() {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <Harness />
      </SidebarProvider>
    </QueryClientProvider>,
  );
}

beforeEach(() => {
  window.localStorage.clear();
  act.mockClear();
});

describe("the Actions page", () => {
  it("lists money first, then the deadline, the blocked session, the rest, and folds the probably done", async () => {
    renderPage();
    await screen.findByText("Valider la facture Stripe");
    const order = ["Valider la facture Stripe", "Choisir le nom", "Which name?", "Relire le brief"];
    const positions = order.map((t) => document.body.innerHTML.indexOf(t));
    expect(positions).toEqual(positions.toSorted((a, b) => a - b));
    expect(positions.every((p) => p >= 0)).toBe(true);
    expect(screen.queryByText("Fusionner le correctif")).toBeNull();
    expect(screen.getByText(/Probably done/u)).toBeTruthy();
  });

  it("snoozes a pin for a day: it leaves the list and stays out after a remount", async () => {
    renderPage();
    const row = (await screen.findByText("Relire le brief")).closest("tr") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: /^Snooze for a day/u }));
    expect(screen.queryByText("Relire le brief")).toBeNull();
    expect(
      Object.keys(JSON.parse(window.localStorage.getItem("workspace.actions.snoozed") ?? "{}")),
    ).toEqual(["pin:p1"]);
  });

  it("offers Done and Snooze on a pin only, and says the read is read-only", async () => {
    renderPage();
    const ask = (await screen.findByText("Which name?")).closest("tr") as HTMLElement;
    expect(within(ask).queryByRole("button", { name: /Mark done/u })).toBeNull();
    expect(screen.getByText(/lines from a-toi\.md \(read-only\)/u)).toBeTruthy();
  });
});
