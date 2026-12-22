import { LIST_PLACE, type ReaderPlace, type ReaderTab } from "@overlord/core/dock/readers";
import { MOTION_PUSH_PX } from "@overlord/core/tokens/motion";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { domMax, LazyMotion } from "motion/react";
import { type ReactNode, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { Button } from "@/components/atoms/Button";
import { Dialog, DialogContent, DialogTitle, DialogTrigger } from "@/components/molecules/Dialog";
import { Sheet, SheetContent, SheetTitle } from "@/components/molecules/Sheet";
import { FloatingWork } from "@/features/notify/WorkSlot";
import { notifications, postNotice } from "@/lib/notify";
import { stubMatchMedia } from "@/test/matchMedia";
import { HeldAnswerActions } from "./HeldAnswerActions";
import { ANSWER_HOLD_MS, holdAnswer, resetHeldAnswers, useHeldFailure } from "./heldAnswers";
import { type ReaderEntry, ReaderPush } from "./ReaderPush";

const close = vi.fn();

function Failure() {
  return <p data-testid="failure">{useHeldFailure("questions", "ask:1") ?? "none"}</p>;
}

let place: ReaderPlace = LIST_PLACE;
let setPlaceState: (patch: Partial<ReaderPlace>) => void = () => undefined;

vi.mock("@/features/dock/DockProvider", () => ({
  useDockReaders: () => ({
    close,
    open: vi.fn(),
    placeOf: () => place,
    setPlace: (_tab: ReaderTab, patch: Partial<ReaderPlace>) => setPlaceState(patch),
    toggle: vi.fn(),
  }),
}));

type Entry = ReaderEntry & { readonly title: string };

const ENTRIES: readonly Entry[] = [
  { filterText: "main session which plan", group: "asks", id: "ask:1", title: "Which plan?" },
  { filterText: "dee billing merge", group: "asks", id: "ask:2", title: "Merge billing?" },
  { filterText: "ivo triage", group: "asks", id: "ask:3", title: "Triage tests?" },
  { filterText: "cy sudo restore", group: "approvals", id: "user:9", title: "Run sudo" },
];

function Harness({
  entries,
  initial,
}: {
  entries: readonly Entry[];
  initial?: Partial<ReaderPlace>;
}) {
  const [current, setCurrent] = useState<ReaderPlace>({ ...LIST_PLACE, ...initial });
  place = current;
  setPlaceState = (patch) => setCurrent((was) => ({ ...was, ...patch }));
  return (
    <ReaderPush<Entry>
      entries={entries}
      goneText={(entry) => <>{entry.title} was answered elsewhere.</>}
      groups={[
        { heading: "ASKS", key: "asks" },
        { heading: "APPROVALS", key: "approvals" },
      ]}
      headline="3 asks · 1 approvals"
      noun="Question"
      renderReader={(
        entry,
        controls,
      ): { heading: string; body: ReactNode; actions: ReactNode } => ({
        actions: (
          <>
            <button data-reader-primary onClick={controls.advance} type="button">
              Send
            </button>
            <button onClick={controls.back} type="button">
              Close reader
            </button>
          </>
        ),
        body: <input aria-label="Answer" />,
        heading: entry.title,
      })}
      renderRow={(entry) => <span>{entry.title}</span>}
      tab="questions"
      title="Questions"
    />
  );
}

beforeEach(() => {
  stubMatchMedia(false);
  close.mockClear();
  notifications.clear();
});
afterEach(() => {
  resetHeldAnswers();
  vi.useRealTimers();
});

describe("ReaderPush list", () => {
  it("shows group heads with counts that add up and only the list", () => {
    render(<Harness entries={ENTRIES} />);
    expect(screen.getByText("ASKS").textContent).toBe("ASKS3");
    expect(screen.getByText("APPROVALS").textContent).toBe("APPROVALS1");
    expect(screen.queryByRole("region")).toBeNull();
  });

  it("opens the reader on click and focuses its heading, announcing the position", async () => {
    render(<Harness entries={ENTRIES} />);
    await userEvent.click(screen.getByRole("button", { name: /Merge billing/u }));
    const region = screen.getByRole("region", { name: "Merge billing?" });
    expect(document.activeElement).toBe(within(region).getByRole("heading"));
    expect(screen.queryByRole("list", { name: "Questions" })).toBeNull();
    await vi.waitFor(() => expect(screen.getByText("Question 2 of 4")).toBeTruthy());
  });

  it("moves the cursor with arrows and J/K and opens with Enter", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} />);
    await user.keyboard("{ArrowDown}");
    await user.keyboard("j");
    await user.keyboard("{ArrowUp}");
    await user.keyboard("{Enter}");
    expect(screen.getByRole("region", { name: "Merge billing?" })).toBeTruthy();
  });

  it("closes the tab on Escape in the list", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} />);
    await user.keyboard("{Escape}");
    expect(close).toHaveBeenCalledWith("questions");
  });

  it("filters above twelve entries, focuses the field on / and counts within the filter", async () => {
    const many: Entry[] = Array.from({ length: 14 }, (_, i) => ({
      filterText: i === 4 ? "needle" : `row ${i}`,
      group: "asks",
      id: `ask:${i}`,
      title: `Row ${i}`,
    }));
    const user = userEvent.setup();
    render(<Harness entries={many} />);
    await user.keyboard("/");
    const field = screen.getByRole("searchbox", { name: "Filter questions" });
    expect(document.activeElement).toBe(field);
    await user.keyboard("needle");
    expect(screen.getByText(/1 of 14 · filtered/u)).toBeTruthy();
    expect(screen.queryByText("Row 3")).toBeNull();
    // Esc in a field leaves the field first and does not close the tab.
    await user.keyboard("{Escape}");
    expect(document.activeElement).not.toBe(field);
    expect(close).not.toHaveBeenCalled();
  });

  it("does not filter at twelve entries", () => {
    render(
      <Harness
        entries={Array.from({ length: 12 }, (_, i) => ({
          filterText: "x",
          group: "asks",
          id: `a:${i}`,
          title: `R${i}`,
        }))}
      />,
    );
    expect(screen.queryByRole("searchbox")).toBeNull();
  });

  it("shows the empty state with a button that closes the tab", async () => {
    render(<Harness entries={[]} />);
    expect(screen.getByRole("status").textContent).toContain("Nothing waits on you.");
    await userEvent.click(screen.getByRole("button", { name: "Back to the Dashboard" }));
    expect(close).toHaveBeenCalledWith("questions");
  });
});

describe("ReaderPush reader", () => {
  const open = { item: "ask:2", view: "reader" } as const;

  it("moves between entries with arrows, J/K and the buttons; N of M", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} initial={open} />);
    // Its numbers are separate rolling counts: read the whole "N of M".
    expect(document.querySelector("[data-reader-position]")?.textContent).toBe("2 of 4");
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
    await user.keyboard("k");
    await user.click(screen.getByRole("button", { name: "Previous question" }));
    expect(screen.getByRole("region", { name: "Which plan?" })).toBeTruthy();
    expect(
      (screen.getByRole("button", { name: "Previous question" }) as HTMLButtonElement).disabled,
    ).toBe(true);
  });

  it("goes back to the list on Escape and ←, with focus on the row just read", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} initial={open} />);
    await user.keyboard("{Escape}");
    expect(close).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: /Merge billing/u }));
    await user.click(screen.getByRole("button", { name: /Merge billing/u }));
    await user.keyboard("{ArrowLeft}");
    expect(screen.getByRole("list", { name: "Questions" })).toBeTruthy();
  });

  it("ignores keys typed in a field; Escape first blurs it, a second goes back", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} initial={open} />);
    const field = screen.getByRole("textbox", { name: "Answer" });
    await user.click(field);
    await user.keyboard("jk{ArrowDown}");
    expect(screen.getByRole("region", { name: "Merge billing?" })).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(document.activeElement).not.toBe(field);
    expect(screen.getByRole("region", { name: "Merge billing?" })).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("list", { name: "Questions" })).toBeTruthy();
  });

  it("ignores keys inside a booldeck", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} initial={open} />);
    const deck = document.createElement("div");
    deck.setAttribute("data-booldeck", "");
    deck.tabIndex = 0;
    screen.getByRole("region").appendChild(deck);
    deck.focus();
    await user.keyboard("{ArrowDown}{Escape}");
    expect(screen.getByRole("region", { name: "Merge billing?" })).toBeTruthy();
  });

  it("clicks the primary button on ⌘↵ and moves to the next unanswered entry", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} initial={open} />);
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
  });

  it("leaves the send chord to an open dialog, even before focus moves inside it", async () => {
    const user = userEvent.setup();
    render(
      <>
        <Harness entries={ENTRIES} initial={open} />
        <Dialog>
          <DialogTrigger render={<Button />}>Open confirmation</DialogTrigger>
          <DialogContent>
            <DialogTitle>Confirm change</DialogTitle>
            <input aria-label="Confirmation" />
          </DialogContent>
        </Dialog>
      </>,
    );
    const heading = screen.getByRole("heading", { name: "Merge billing?" });
    await user.click(screen.getByRole("button", { name: "Open confirmation" }));
    const dialog = await screen.findByRole("dialog", { name: "Confirm change" });
    fireEvent.keyDown(heading, { ctrlKey: true, key: "Enter" });
    await user.type(within(dialog).getByRole("textbox"), "confirm", { skipClick: true });
    await user.keyboard("{Meta>}{Enter}{/Meta}");
    expect(heading.closest("section")?.isConnected).toBe(true);
    await user.keyboard("{Escape}");
    await user.click(screen.getByRole("heading", { name: "Merge billing?" }));
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
  });

  it("keeps navigation, field Escape and the send chord in the dock's own sheet", async () => {
    const user = userEvent.setup();
    const onOpenChange = vi.fn();
    render(
      <Sheet onOpenChange={onOpenChange} open>
        <SheetContent data-dock="" showCloseButton={false}>
          <SheetTitle>Side panel</SheetTitle>
          <Harness entries={ENTRIES} initial={open} />
        </SheetContent>
      </Sheet>,
    );
    const dock = await screen.findByRole("dialog", { name: "Side panel" });
    await user.click(within(dock).getByRole("heading", { name: "Merge billing?" }));
    await user.keyboard("{ArrowDown}");
    expect(within(dock).getByRole("region", { name: "Triage tests?" })).toBeTruthy();
    await user.type(within(dock).getByRole("textbox", { name: "Answer" }), "k");
    await user.keyboard("{ArrowUp}{Escape}");
    expect(within(dock).getByRole("region", { name: "Triage tests?" })).toBeTruthy();
    expect(document.activeElement).not.toBe(within(dock).getByRole("textbox", { name: "Answer" }));
    await user.click(within(dock).getByRole("heading", { name: "Triage tests?" }));
    await user.keyboard("{Control>}{Enter}{/Control}");
    expect(within(dock).getByRole("region", { name: "Run sudo" })).toBeTruthy();
    await user.keyboard("{Escape}");
    expect(within(dock).getByRole("list", { name: "Questions" })).toBeTruthy();
    expect(onOpenChange).not.toHaveBeenCalled();
  });

  it("advance skips answered entries and returns to the list after the last", async () => {
    const entries = ENTRIES.map((e) => (e.id === "ask:3" ? { ...e, unanswered: false } : e));
    const user = userEvent.setup();
    render(<Harness entries={entries} initial={open} />);
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("region", { name: "Run sudo" })).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("region", { name: "Which plan?" })).toBeTruthy();
    const only = [ENTRIES[0] as Entry];
    const second = render(<Harness entries={only} initial={{ item: "ask:1", view: "reader" }} />);
    await user.click(within(second.container).getByRole("button", { name: "Send" }));
    expect(within(second.container).getByRole("list", { name: "Questions" })).toBeTruthy();
  });

  it("steps from a gone filtered entry to its filtered neighbor", async () => {
    const user = userEvent.setup();
    const filtered = { ...open, filter: "match" };
    const entries = ENTRIES.map((entry, at) =>
      at === 1 || at === 3 ? { ...entry, filterText: "match" } : entry,
    );
    const { rerender } = render(<Harness entries={entries} initial={filtered} />);
    rerender(<Harness entries={entries.filter((e) => e.id !== "ask:2")} initial={filtered} />);
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("region", { name: "Run sudo" })).toBeTruthy();
  });

  it("continues from the surviving successor when earlier rows disappear with the open one", async () => {
    const user = userEvent.setup();
    const later = { filterText: "later", group: "approvals", id: "user:10", title: "Later" };
    const entries = [...ENTRIES, later];
    const { rerender } = render(<Harness entries={entries} initial={open} />);
    rerender(<Harness entries={entries.slice(2)} initial={open} />);
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
  });

  it("advances from a filtered reader at its actual position in the full list", async () => {
    const user = userEvent.setup();
    render(<Harness entries={ENTRIES} initial={{ ...open, filter: "billing" }} />);
    await user.click(screen.getByRole("button", { name: "Send" }));
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
  });

  it("keeps the last seen entry with a status banner when it leaves the live list", () => {
    const { rerender } = render(<Harness entries={ENTRIES} initial={open} />);
    rerender(<Harness entries={ENTRIES.filter((e) => e.id !== "ask:2")} initial={open} />);
    expect(screen.getByRole("region", { name: "Merge billing?" })).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain(
      "Merge billing? was answered elsewhere.",
    );
  });
});

/** The px the element is shifted along X by its inline transform, 0 when it has none. */
function shiftOf(el: Element | null): number {
  const transform = el instanceof HTMLElement ? el.style.transform : "";
  return Number(/translateX\((-?[\d.]+)px\)/u.exec(transform)?.[1] ?? 0);
}

describe("ReaderPush push", () => {
  // Motion's animation features, loaded at once (the app loads them after the first paint): the surfaces really move.
  const animated = (entries: readonly Entry[]) => (
    <LazyMotion features={domMax}>
      <Harness entries={entries} />
    </LazyMotion>
  );

  it("slides the reader in from the right over the leaving list, then leaves focus on its heading", async () => {
    render(animated(ENTRIES));
    await userEvent.click(screen.getByRole("button", { name: /Merge billing/u }));
    const reader = document.querySelector("[data-surface=reader]");
    const list = document.querySelector("[data-surface=list]");
    expect(shiftOf(reader)).toBeGreaterThan(0);
    expect(shiftOf(reader)).toBeLessThanOrEqual(MOTION_PUSH_PX);
    // The list is still drawn while it recedes, but out of reach: no pointer, no focus, no screen reader.
    expect(list?.getAttribute("aria-hidden")).toBe("true");
    expect(list?.hasAttribute("inert")).toBe(true);
    await vi.waitFor(() => expect(document.querySelector("[data-surface=list]")).toBeNull());
    await vi.waitFor(() =>
      expect(shiftOf(document.querySelector("[data-surface=reader]"))).toBe(0),
    );
    const region = screen.getByRole("region", { name: "Merge billing?" });
    expect(document.activeElement).toBe(within(region).getByRole("heading"));
  });

  it("only cross-fades for a reader who asked for less motion", async () => {
    stubMatchMedia(true);
    render(animated(ENTRIES));
    await userEvent.click(screen.getByRole("button", { name: /Merge billing/u }));
    const reader = document.querySelector<HTMLElement>("[data-surface=reader]");
    expect(shiftOf(reader)).toBe(0);
    expect(Number(reader?.style.opacity)).toBeLessThan(1);
    await vi.waitFor(() => expect(document.querySelector("[data-surface=list]")).toBeNull());
    const region = screen.getByRole("region", { name: "Merge billing?" });
    expect(document.activeElement).toBe(within(region).getByRole("heading"));
  });

  it("goes back with focus on the row just read, the reader leaving out of reach", async () => {
    const user = userEvent.setup();
    render(animated(ENTRIES));
    await user.click(screen.getByRole("button", { name: /Triage tests/u }));
    await vi.waitFor(() => expect(document.querySelector("[data-surface=list]")).toBeNull());
    await user.keyboard("{Escape}");
    expect(document.querySelector("[data-surface=reader]")?.getAttribute("aria-hidden")).toBe(
      "true",
    );
    expect(document.activeElement).toBe(screen.getByRole("button", { name: /Triage tests/u }));
    await vi.waitFor(() => expect(document.querySelector("[data-surface=reader]")).toBeNull());
    expect(document.activeElement).toBe(screen.getByRole("button", { name: /Triage tests/u }));
  });
});

describe("held answers", () => {
  it("offers two rapid answers their own Undo in order, and neither sends after cancellation", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const timerUser = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    const first = vi.fn().mockResolvedValue(undefined);
    const second = vi.fn().mockResolvedValue(undefined);
    render(
      <>
        <Harness entries={ENTRIES} />
        <FloatingWork />
      </>,
    );
    act(() => {
      holdAnswer({ id: "ask:1", label: "First answer", send: first, tab: "questions" });
      holdAnswer({ id: "ask:2", label: "Second answer", send: second, tab: "questions" });
    });
    expect(screen.getByRole("toolbar", { name: "Sent" }).textContent).toContain("First answer");
    await timerUser.click(screen.getByRole("button", { name: "Undo" }));
    expect(screen.getByText("Which plan?")).toBeTruthy();
    expect(screen.getByRole("toolbar", { name: "Sent" }).textContent).toContain("Second answer");
    await timerUser.click(screen.getByRole("button", { name: "Undo" }));
    expect(screen.getByText("Merge billing?")).toBeTruthy();
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS * 2));
    expect(first).not.toHaveBeenCalled();
    expect(second).not.toHaveBeenCalled();
  });

  it("gives a queued answer its full Undo window after the preceding answer is sent", async () => {
    vi.useFakeTimers();
    const first = vi.fn().mockResolvedValue(undefined);
    const second = vi.fn().mockResolvedValue(undefined);
    act(() => {
      holdAnswer({ id: "ask:1", label: "First answer", send: first, tab: "questions" });
      holdAnswer({ id: "ask:2", label: "Second answer", send: second, tab: "questions" });
    });
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(first).toHaveBeenCalledOnce();
    expect(second).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(second).toHaveBeenCalledOnce();
  });

  it("keeps a dismissed answer when unrelated work then offers Undo", async () => {
    vi.useFakeTimers();
    const send = vi.fn().mockResolvedValue(undefined);
    const queued = vi.fn().mockResolvedValue(undefined);
    render(<FloatingWork />);
    act(() => {
      holdAnswer({ id: "ask:1", label: "First answer", send, tab: "questions" });
      holdAnswer({ id: "ask:2", label: "Second answer", send: queued, tab: "questions" });
    });
    expect(send).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss Sent" }));
    expect(screen.queryByText(/First answer/u)).toBeNull();
    const undoOther = vi.fn();
    act(() => {
      postNotice({
        area: "Tests",
        kind: "success",
        title: "Another change",
        undo: { ms: Infinity, run: undoOther },
      });
    });
    expect(screen.getByRole("toolbar", { name: "Another change" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(undoOther).toHaveBeenCalledOnce();
    expect(send).toHaveBeenCalledOnce();
    expect(queued).toHaveBeenCalledOnce();
  });

  it.each(["Undo answer", "Send now", "expiry"] as const)(
    "resolves a local answer through %s while unrelated Undo still owns the global slot",
    async (resolution) => {
      vi.useFakeTimers();
      const send = vi.fn().mockResolvedValue(undefined);
      render(
        <>
          <Harness entries={ENTRIES} />
          <HeldAnswerActions place="dock" />
          <FloatingWork />
        </>,
      );
      act(() => {
        postNotice({
          area: "Tests",
          kind: "success",
          title: "Another change",
          undo: { ms: Infinity, run: vi.fn() },
        });
        holdAnswer({ id: "ask:1", label: "First answer", send, tab: "questions" });
      });
      const unrelated = screen.getByRole("toolbar", { name: "Another change" });
      expect(screen.queryByRole("toolbar", { name: "Sent" })).toBeNull();
      expect(screen.queryByText("Which plan?")).toBeNull();
      expect(screen.getByText(/Answer pending.*First answer/u)).toBeTruthy();
      await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS - 1));
      expect(send).not.toHaveBeenCalled();
      if (resolution !== "expiry") {
        fireEvent.click(screen.getByRole("button", { name: resolution }));
        if (resolution === "Undo answer") {
          expect(screen.getByText("Which plan?")).toBeTruthy();
          expect(send).not.toHaveBeenCalled();
        } else {
          expect(send).toHaveBeenCalledOnce();
        }
      }
      await act(() => vi.advanceTimersByTimeAsync(1));
      expect(send).toHaveBeenCalledTimes(resolution === "Undo answer" ? 0 : 1);
      expect(screen.queryByRole("button", { name: "Undo answer" })).toBeNull();
      expect(screen.getByRole("toolbar", { name: "Another change" })).toBe(unrelated);
    },
  );

  it("moves a preempted answer between local and global Undo without resetting its deadline or losing the next answer", async () => {
    vi.useFakeTimers();
    const first = vi.fn().mockResolvedValue(undefined);
    const second = vi.fn().mockResolvedValue(undefined);
    render(
      <>
        <Harness entries={ENTRIES} />
        <HeldAnswerActions place="dock" />
        <FloatingWork />
      </>,
    );
    act(() => {
      holdAnswer({ id: "ask:1", label: "First answer", send: first, tab: "questions" });
      holdAnswer({ id: "ask:2", label: "Second answer", send: second, tab: "questions" });
    });
    expect(screen.getByRole("toolbar", { name: "Sent" }).textContent).toContain("First answer");
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS / 2));
    act(() => {
      postNotice({
        area: "Tests",
        kind: "success",
        title: "Another change",
        undo: { ms: Infinity, run: vi.fn() },
      });
    });
    expect(screen.getByText(/Answer pending.*First answer/u)).toBeTruthy();
    expect(screen.queryByText("Which plan?")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Dismiss Another change" }));
    expect(screen.queryByRole("button", { name: "Undo answer" })).toBeNull();
    expect(screen.getByRole("toolbar", { name: "Sent" }).textContent).toContain("First answer");
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS / 2));
    expect(first).toHaveBeenCalledOnce();
    expect(second).not.toHaveBeenCalled();
    expect(screen.getByRole("toolbar", { name: "Sent" }).textContent).toContain("Second answer");
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(second).toHaveBeenCalledOnce();
  });

  it("advances a newly held filtered entry without jumping to an earlier nonmatching row", () => {
    vi.useFakeTimers();
    const send = vi.fn().mockResolvedValue(undefined);
    render(
      <Harness entries={ENTRIES} initial={{ filter: "billing", item: "ask:2", view: "reader" }} />,
    );
    act(() => holdAnswer({ id: "ask:2", label: "Merge now", send, tab: "questions" }));
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
  });

  it("hides the entry at once, advances the open reader and sends after the hold", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const send = vi.fn().mockResolvedValue(undefined);
    render(<Harness entries={ENTRIES} initial={{ item: "ask:2", view: "reader" }} />);
    act(() => holdAnswer({ id: "ask:2", label: "Merge now", send, tab: "questions" }));
    expect(screen.getByRole("region", { name: "Triage tests?" })).toBeTruthy();
    expect(send).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(send).toHaveBeenCalledOnce();
  });

  it("brings the entry back and does not send when Undo runs", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const send = vi.fn().mockResolvedValue(undefined);
    render(<Harness entries={ENTRIES} />);
    act(() => holdAnswer({ id: "ask:1", label: "Merge now", send, tab: "questions" }));
    expect(screen.queryByText("Which plan?")).toBeNull();
    const notice = notifications.snapshot().entries.find((n) => n.notice.undo !== undefined);
    act(() => notice?.notice.undo?.run());
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS * 2));
    expect(send).not.toHaveBeenCalled();
    expect(screen.getByText("Which plan?")).toBeTruthy();
  });

  it("brings the entry back and records the failure when the send rejects", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    render(
      <>
        <Harness entries={ENTRIES} />
        <Failure />
      </>,
    );
    act(() =>
      holdAnswer({
        id: "ask:1",
        label: "x",
        send: () => Promise.reject(new Error("overlordd refused")),
        tab: "questions",
      }),
    );
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
    expect(screen.getByTestId("failure").textContent).toContain("overlordd refused");
    expect(screen.getByText("Which plan?")).toBeTruthy();
  });
});
