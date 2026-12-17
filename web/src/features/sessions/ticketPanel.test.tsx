import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { unsaid } from "@overlord/api/testing/said";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import { clockOf, dayLabel, dayOf } from "@overlord/core/sessions/history";
import { marginOf, progressText } from "@overlord/core/sessions/progress";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SidebarProvider } from "@/components/ui/sidebar";
import { TICKETS_VIEW, TicketsPage } from "./TicketsPage";

const NOW = 1_800_000_020_000;

type Patch = {
  readonly alerts?: readonly { kind: string; since: string | null; detail: string }[];
  readonly state?: Record<string, unknown> | null;
  readonly watcher?: Record<string, unknown>;
  readonly waiting?: Record<string, unknown>;
  /** The `panel.section.progress` flag; absent leaves the fixture's own (on). */
  readonly progress?: boolean;
  /** The node Ann, `fix-login`'s session, runs on (`HomeView.node`); absent runs it on this machine. */
  readonly node?: Record<string, unknown>;
};

/** The Tasks page with `fix-login`'s panel open, its watcher's state and the watcher itself patched. */
function openPanel({ alerts, state, watcher, waiting, progress, node }: Patch = {}): HTMLElement {
  const subjects = fixture.table.subjects.map((s) => {
    if (s.slug !== "fix-login" || s.watcher === undefined) {
      return s;
    }
    const patched = state === null ? null : { ...s.watcher.state, ...state };
    return {
      ...s,
      ...(alerts === undefined ? {} : { alerts }),
      ...(waiting === undefined ? {} : { waiting }),
      watcher: { ...s.watcher, ...watcher, state: patched },
    };
  });
  const snapshot = snapshotOf({
    ...fixture,
    ...(progress === undefined ? {} : { sections: { ...fixture.sections, progress } }),
    ...(node === undefined
      ? {}
      : {
          status: {
            ...fixture.status,
            sessions: fixture.status.sessions.map((s) => (s.name === "Ann" ? { ...s, node } : s)),
          },
        }),
    table: { ...fixture.table, subjects },
  });
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SidebarProvider>
        <TicketsPage
          hrefOf={() => "#"}
          hrefOfTicket={() => "#"}
          now={NOW}
          onView={vi.fn()}
          open={vi.fn()}
          project="/test/workspace"
          show={vi.fn()}
          shown="fix-login"
          snapshot={snapshot}
          view={TICKETS_VIEW}
        />
      </SidebarProvider>
    </QueryClientProvider>,
  );
  return screen.getByRole("region", { name: "Fix the login redirect" });
}

const stateLine = (panel: HTMLElement) =>
  panel.querySelector("[data-slot=ticket-state]") as HTMLElement;

const tooltip = () => document.querySelector("[data-slot=tooltip-content]")?.textContent;

beforeEach(() => {
  window.localStorage.clear();
  serve({});
});
afterEach(cleanup);

describe("the ticket panel's state line", () => {
  it("reads before → now : what a waiting state waits on, with no Before row", () => {
    const panel = openPanel({
      state: {
        current_status: "waiting",
        previous_status: "testing",
        waiting_on: "CI on vigie PRs",
      },
    });
    const line = stateLine(panel);
    expect(within(line).getByText("testing")).toBeTruthy();
    expect(within(line).getByText("waiting")).toBeTruthy();
    expect(within(line).getByText("CI on vigie PRs")).toBeTruthy();
    expect(line.textContent?.indexOf("testing")).toBeLessThan(
      line.textContent?.indexOf("waiting") ?? 0,
    );
    expect(within(panel).queryByText("Before")).toBeNull();
  });

  it("says a blocked state has no reason when none is stored, in the warn tone", () => {
    const panel = openPanel({ state: { current_status: "blocked", waiting_on: "" } });
    const line = stateLine(panel);
    expect(within(line).getByText("no reason recorded")).toBeTruthy();
    expect(within(line).getByText("blocked").parentElement?.className).toContain("text-warn");
  });

  it("draws only the current tag, with no arrow, when there is no previous state", () => {
    const panel = openPanel({ state: { previous_status: "" } });
    const line = stateLine(panel);
    expect(within(line).getByText("implementing")).toBeTruthy();
    expect(line.querySelector("svg")).toBeNull();
    expect(line.textContent).not.toContain("researching");
  });

  it("cuts a long reason to the line, its whole text a tap or Enter away", async () => {
    const reason =
      "the merge call for slot #7 once the base frees and the base turns green again, then CI";
    const panel = openPanel({ state: { current_status: "waiting", waiting_on: reason } });
    const cut = within(stateLine(panel)).getByRole("button", { name: `Reason: ${reason}` });
    expect(within(cut).getByText(reason).className).toContain("truncate");
    await userEvent.click(cut);
    const popup = await screen.findByRole("dialog", { name: "Reason" });
    expect(popup.textContent).toBe(reason);
    await userEvent.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Reason" })).toBeNull());
    cut.focus();
    await userEvent.keyboard("{Enter}");
    expect(await screen.findByRole("dialog", { name: "Reason" })).toBeTruthy();
  });

  it("says nothing after the state for a state that waits on nothing: the summary is the Now line's alone", () => {
    const panel = openPanel();
    expect(stateLine(panel).textContent).not.toContain("the fix is in the guard");
    expect(panel.querySelector("[data-slot=ticket-summary]")?.textContent).toContain(
      "the fix is in the guard",
    );
  });
});

describe("the progress bar's margin of error", () => {
  it("maps confidence to points: wider the lower it is", () => {
    expect(marginOf(1)).toBe(0);
    expect(marginOf(0.9)).toBe(5);
    expect(marginOf(0.2)).toBe(40);
    expect(marginOf(0)).toBe(50);
    expect(progressText(0.8, 0.83)).toBe("80%, ±9 points, confidence 83%");
  });

  it("names both numbers and draws a narrow band at high confidence", () => {
    const panel = openPanel({ state: { confidence: { reason: "r", value: 0.9 }, progress: 0.5 } });
    const bar = within(panel).getByRole("progressbar");
    expect(bar.getAttribute("aria-label")).toBe("Progress 50%, confidence 90%");
    expect(bar.getAttribute("aria-valuetext")).toBe("50%, ±5 points, confidence 90%");
    const band = bar.querySelector<HTMLElement>("[data-slot=progress-band]");
    expect(band?.style.left).toBe("45%");
    expect(band?.style.width).toBe("10%");
  });

  it("draws a wide band at low confidence", () => {
    const panel = openPanel({ state: { confidence: { reason: "r", value: 0.2 }, progress: 0.5 } });
    const bar = within(panel).getByRole("progressbar");
    expect(bar.getAttribute("aria-valuetext")).toBe("50%, ±40 points, confidence 20%");
    const band = bar.querySelector<HTMLElement>("[data-slot=progress-band]");
    expect(band?.style.left).toBe("10%");
    expect(band?.style.width).toBe("80%");
  });

  it("keeps the band inside the track at the ends", () => {
    const panel = openPanel({ state: { confidence: { reason: "r", value: 0 }, progress: 0.98 } });
    const band = within(panel)
      .getByRole("progressbar")
      .querySelector<HTMLElement>("[data-slot=progress-band]");
    expect(band?.style.left).toBe("48%");
    expect(band?.style.width).toBe("52%");
  });

  it("draws the same bar in the table's Progress column", () => {
    openPanel({ state: { confidence: { reason: "r", value: 0.2 }, progress: 0.5 } });
    const row = within(screen.getByRole("table", { name: "Tasks" }))
      .getByText("Fix the login redirect")
      .closest("tr") as HTMLElement;
    expect(within(row).getByRole("progressbar").getAttribute("aria-valuetext")).toBe(
      "50%, ±40 points, confidence 20%",
    );
  });

  it("leaves the Progress row out of the panel entirely while the flag is off, keeping the summary", () => {
    const panel = openPanel({ progress: false });
    expect(panel.querySelector("[data-slot=ticket-progress]")).toBeNull();
    expect(within(panel).queryByRole("progressbar")).toBeNull();
    expect(within(panel).queryByRole("button", { name: "Why this confidence" })).toBeNull();
    // The flag hides the progress alone: the state line and the summary stay, and no empty row is left behind.
    expect(stateLine(panel)).toBeTruthy();
    expect(panel.querySelector("[data-slot=ticket-summary]")?.textContent).toContain(
      "the fix is in the guard",
    );
  });
});

describe("the ticket's note as Markdown", () => {
  it("draws structure, and never raw HTML, scripts or javascript: links from an untrusted note", () => {
    const summary =
      "## Headline\n\n- first `#157`\n- second **bold**\n\n<script>alert(1)</script><img src=x onerror=alert(1)>\n\n[bad](javascript:alert(1)) [ok](https://example.com/pr/1)";
    const panel = openPanel({ state: { summary } });
    const body = panel.querySelector("[data-slot=ticket-summary]");
    expect(body?.querySelectorAll("li")).toHaveLength(2);
    expect(body?.querySelector("strong")?.textContent).toBe("bold");
    expect(body?.querySelector("script, img, [onerror]")).toBeNull();
    expect(body?.querySelector('a[href^="javascript:"]')).toBeNull();
    expect(body?.querySelector('a[href="https://example.com/pr/1"]')).not.toBeNull();
  });

  it("keeps the row's excerpt plain, with no Markdown syntax", () => {
    openPanel({ state: { summary: "## Done\n\n- **merged** `#157`" } });
    expect(screen.getAllByText("Done · merged #157").length).toBeGreaterThan(0);
  });
});

describe("the confidence info icon", () => {
  it("opens from the keyboard and closes on Escape", async () => {
    const panel = openPanel();
    const icon = within(panel).getByRole("button", { name: "Why this confidence" });
    await userEvent.tab();
    while (document.activeElement !== icon && document.activeElement !== document.body) {
      await userEvent.tab();
    }
    expect(document.activeElement).toBe(icon);
    await userEvent.keyboard("{Enter}");
    const popup = await screen.findByText("The turns name the file and the failing test.");
    expect(popup).toBeTruthy();
    expect(screen.getByRole("dialog", { name: "42%, ±10 points, confidence 80%" })).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(() =>
      expect(screen.queryByText("The turns name the file and the failing test.")).toBeNull(),
    );
  });

  it("opens on a tap", async () => {
    const panel = openPanel();
    await userEvent.click(within(panel).getByRole("button", { name: "Why this confidence" }));
    expect(await screen.findByText("The turns name the file and the failing test.")).toBeTruthy();
  });
});

describe("the ticket panel's header zone", () => {
  it("says when the watcher last wrote beside the pill, its day and time in its tooltip and, for touch, its clock time written out in the history's format", async () => {
    const at = "2027-01-15T07:59:40Z";
    const panel = openPanel();
    const updated = within(panel).getByText(/^Updated .+ ago/u);
    expect(updated.getAttribute("datetime")).toBe(at);
    const clock = updated.querySelector("[data-slot=ticket-updated-clock]");
    // The history below the facts writes its clock as `09:00`; the panel's own reads the same, never `8:59 AM`.
    expect(clock?.textContent).toBe(` · ${clockOf(at)}`);
    expect(clock?.textContent).toMatch(/^ · \d{2}:\d{2}$/u);
    expect(clock?.className).toContain("pointer-coarse:inline");
    await userEvent.hover(updated);
    await waitFor(() => expect(tooltip()).toBe(`${dayLabel(dayOf(at), NOW)}, ${clockOf(at)}`), {
      timeout: 2000,
    });
    expect(tooltip()).not.toContain(at);
    expect(within(panel).queryByText("Last error")).toBeNull();
  });

  it("leads its facts with the chip that answers the session's ask, as the row does", () => {
    const panel = openPanel();
    const facts = panel.querySelector("[data-slot=dock-row] > div") as HTMLElement;
    const chip = within(facts).getByRole("button", { name: "Asks you: answer Ann's ask" });
    expect(facts.firstElementChild).toBe(chip);
  });

  it("opens the session's chat with a button named for it", () => {
    const link = within(openPanel()).getByRole("link", { name: "Open chat with Ann" });
    expect(link.getAttribute("data-slot")).toBeNull();
    expect(link.textContent).toBe("Open chat");
    expect(link.className).toContain("rounded");
  });

  it("carries the row's task menu, so the owner acts on the task without closing its panel", async () => {
    const panel = openPanel();
    await userEvent.click(within(panel).getByRole("button", { name: "Actions for fix-login" }));
    expect(await screen.findByRole("menuitem", { name: /^Answer Ann/u })).toBeTruthy();
  });

  it("draws no Updated when the watcher never read the ticket", () => {
    const panel = openPanel({ watcher: { last_ok: null } });
    expect(within(panel).queryByText(/^Updated /u)).toBeNull();
  });
});

describe("the last error", () => {
  it("is a danger card with the error text when there is one", () => {
    const panel = openPanel({
      watcher: { error: "the model run failed (exit 2): 429 overloaded" },
    });
    const card = within(panel).getByRole("alert");
    expect(card.className).toContain("bg-destructive-soft");
    expect(card.textContent).toContain("Last error");
    expect(card.textContent).toContain("the model run failed (exit 2): 429 overloaded");
  });

  it("is absent, with no dash row, when there is none", () => {
    const panel = openPanel();
    expect(within(panel).queryByRole("alert")).toBeNull();
    expect(within(panel).queryByText("Last error")).toBeNull();
  });
});

describe("the ticket panel's stalled chip", () => {
  it("shows a Stalled chip and its reason when the supervisor holds a stagnation, and nothing otherwise", () => {
    const reason = "run_process `cargo test` idle and silent for 12m";
    const panel = openPanel({ alerts: [{ kind: "stagnant", since: null, detail: reason }] });
    expect(panel.querySelector("[data-slot=ticket-stalled]")?.textContent).toBe("Stalled");
    expect(panel.querySelector("[data-slot=ticket-stalled-reason]")?.textContent).toBe(
      `Stalled: ${reason}`,
    );
    cleanup();
    const quiet = openPanel({
      alerts: [{ kind: "stall", since: null, detail: "idle since 09:00" }],
    });
    expect(quiet.querySelector("[data-slot=ticket-stalled]")).toBeNull();
    expect(quiet.querySelector("[data-slot=ticket-stalled-reason]")).toBeNull();
  });

  it("draws a pin's title, then its Markdown body as a block under the fact alone", async () => {
    // jsdom lays nothing out: every note measures as taller than its clamp, so the toggle draws.
    const scrollHeight = vi.spyOn(Element.prototype, "scrollHeight", "get").mockReturnValue(200);
    const clientHeight = vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(80);
    const panel = openPanel({
      alerts: [{ kind: "stall", since: null, detail: "idle since 09:00" }],
      waiting: {
        detail: "A pin tied to it waits on you.",
        kind: "question",
        said: unsaid("Waiting on you", "A pin tied to it waits on you."),
        note: "Mac VM pool: nearly done",
        note_body: "The pool is **nearly done**\n- ✅ PR #9 merged\n- run `just check`",
        text: "Waiting on you",
      },
    });
    const block = panel.querySelector("[data-slot=ticket-waiting]") as HTMLElement;
    expect(
      (block.querySelector("[data-slot=ticket-waiting-title]") as HTMLElement).textContent,
    ).toBe("Mac VM pool: nearly done");
    const row = within(block).getByText("✅ PR #9 merged").closest("li");
    expect(row?.closest("ul")?.querySelectorAll("li")).toHaveLength(2);
    expect(within(block).getByText("nearly done").tagName).toBe("STRONG");
    expect(within(block).getByText("just check").tagName).toBe("CODE");
    // The panel draws the note itself, so its headline is the fact alone: no word of the note twice.
    expect(block.textContent?.match(/Mac VM pool: nearly done/gu)).toHaveLength(1);
    expect(within(block).getByText("Waiting on you")).toBeTruthy();
    expect(block.textContent).not.toContain("**");
    expect(block.textContent).not.toContain("`");
    const note = block.querySelector("[data-slot=ticket-waiting-note]") as HTMLElement;
    const toggle = within(block).getByRole("button", { name: "The whole note" });
    expect(note.className).toContain("line-clamp-4");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(toggle);
    expect(note.className).not.toContain("line-clamp-4");
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(toggle.textContent).toContain("Less");
    scrollHeight.mockRestore();
    clientHeight.mockRestore();
  });

  it("stops at the title for a note that is a title alone", () => {
    const panel = openPanel({
      alerts: [{ kind: "stall", since: null, detail: "idle since 09:00" }],
      waiting: {
        detail: "A pin tied to it waits on you.",
        kind: "question",
        said: unsaid("Waiting on you", "A pin tied to it waits on you."),
        note: "Pick the queue library",
        text: "Waiting on you",
      },
    });
    const block = panel.querySelector("[data-slot=ticket-waiting]") as HTMLElement;
    expect(within(block).getByText("Pick the queue library")).toBeTruthy();
    expect(block.querySelector("[data-slot=ticket-waiting-note]")).toBeNull();
    expect(within(block).queryByRole("button", { name: "The whole note" })).toBeNull();
  });
});

describe("the ticket panel's node line", () => {
  const laptop = {
    load_at: "2027-01-15T08:00:08Z",
    load_average: 0.42,
    name: "laptop-work",
    online: true,
    parked: null,
    parked_since: null,
  };
  const nodeLine = (panel: HTMLElement) => panel.querySelector("[data-slot=ticket-node]");

  it("says where its session runs, that its node answers, and its last load", () => {
    expect(nodeLine(openPanel({ node: laptop }))?.textContent).toBe(
      "Runs on node laptop-work · online · last load 12s ago, load 0.42",
    );
  });

  it("says node asleep, and when it parked, while its node's silence parks the session", () => {
    const panel = openPanel({
      node: { ...laptop, online: false, parked: "silent", parked_since: "2027-01-15T08:00:15Z" },
    });
    expect(nodeLine(panel)?.textContent).toBe(
      "Runs on node laptop-work · node asleep, parked 5s ago · last load 12s ago, load 0.42",
    );
  });

  it("is not drawn for a session this machine runs", () => {
    expect(nodeLine(openPanel())).toBeNull();
  });
});
