import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { pluginRoutes, REFERENCE_VIEW } from "@overlord/api/testing/plugins";
import { askEntryId } from "@overlord/core/dock/readers";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRouter,
  RouterProvider,
} from "@tanstack/react-router";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/atoms/Tooltip";
import { FloatingWork } from "@/features/notify/WorkSlot";
import { ANSWER_HOLD_MS, resetHeldAnswers } from "@/features/readers/heldAnswers";
import { notifications, postNotice } from "@/lib/notify";
import { stubMatchMedia } from "@/test/matchMedia";
import { DockFrame } from "./Dock";
import { DockProvider, useDockReaders } from "./DockProvider";

const TITLE = "Which region for the index?";
const QUEUED_TITLE = "Which region for the backup?";
const ASK = {
  call: null,
  html: `<form><p>${TITLE}</p><label>Region <input type="text" name="region" required></label></form>`,
  id: 21,
  session: "Lead",
  slug: null,
  urgent: null,
};

let calls: Call[];

function OpenQuestion() {
  const { open } = useDockReaders();
  return (
    <>
      <button onClick={() => open("questions", askEntryId(ASK.id))} type="button">
        Open question
      </button>
      <button onClick={() => open("questions")} type="button">
        Open questions list
      </button>
    </>
  );
}

function renderDock(initialWidth: number, stale = false) {
  let width = initialWidth;
  let measure: () => void = () => undefined;
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    () => new DOMRect(0, 0, width, 800),
  );
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly callback: () => void) {}
      observe(target: Element) {
        if (target.querySelector(":scope > div > #dock-test-page") !== null) {
          measure = this.callback;
        }
      }
      disconnect() {}
      unobserve() {}
    },
  );
  calls = serve({
    ...pluginRoutes({ ...REFERENCE_VIEW, plugins: [] }),
    "GET /api/approvals": () => ({ approvals: [] }),
    "GET /api/dashboard/layout": () => ({ cards: [] }),
    "GET /api/node-approvals": () => ({ approvals: [] }),
    "GET /api/snapshot": () => ({
      ...fixture,
      asks: [
        { ...ASK, created: new Date(Date.now() - (stale ? 27 : 1) * 3_600_000).toISOString() },
        {
          ...ASK,
          created: new Date(Date.now() - 3_600_000).toISOString(),
          html: ASK.html.replace(TITLE, QUEUED_TITLE),
          id: 22,
        },
      ],
    }),
    "POST /api/asks/:id/answer": () => ({ state: "answered" }),
  });
  const root = createRootRoute({
    component: () => (
      <DockProvider main="Lead" project="/test/workspace">
        <DockFrame>
          <div id="dock-test-page">
            <OpenQuestion />
          </div>
        </DockFrame>
        <FloatingWork />
      </DockProvider>
    ),
  });
  const view = render(
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      <TooltipProvider delay={0}>
        <RouterProvider
          router={createRouter({
            history: createMemoryHistory({ initialEntries: ["/"] }),
            routeTree: root,
          })}
        />
      </TooltipProvider>
    </QueryClientProvider>,
  );
  return {
    ...view,
    resize: (next: number) => {
      width = next;
      act(measure);
    },
  };
}

const user = () => userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
const answers = () => calls.filter(({ method }) => method === "POST");

async function openForm() {
  await user().click(await screen.findByRole("button", { name: "Open question" }));
  return fillForm(TITLE);
}

async function fillForm(title: string) {
  const region = await screen.findByRole("region", { name: title });
  const input = within(region).getByRole("textbox", { name: "Region" });
  await user().clear(input);
  await user().type(input, "eu-west");
  return { input, send: within(region).getByRole("button", { name: /^Send/u }) };
}

async function passHold() {
  await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS));
}

beforeEach(() => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  stubMatchMedia(false);
  window.localStorage.clear();
  notifications.clear();
});

afterEach(() => {
  resetHeldAnswers();
  vi.useRealTimers();
});

describe("dock reader answers", () => {
  it("does not offer or accept the Send shortcut for a stale form, but sends an explicit click", async () => {
    renderDock(1100, true);
    const { input, send } = await openForm();
    expect(send.textContent?.trim()).toBe("Send");
    expect(send.getAttribute("aria-keyshortcuts")).toBeNull();
    fireEvent.keyDown(input, { code: "Enter", ctrlKey: true, key: "Enter" });
    await passHold();
    expect(answers()).toEqual([]);
    expect(screen.queryByRole("toolbar", { name: "Sent" })).toBeNull();
    await user().click(send);
    expect(screen.getByRole("toolbar", { name: "Sent" })).toBeTruthy();
    await passHold();
    expect(answers()).toMatchObject([
      { body: { data: { region: "eu-west" } }, path: "/api/asks/21/answer" },
    ]);
  });

  it("keeps the active hold and its deadline between sheet and column", async () => {
    const { resize } = renderDock(800);
    const { send } = await openForm();
    const sheet = screen.getByRole("dialog", { name: "Side panel" });
    await user().click(send);
    expect(within(sheet).getByRole("toolbar", { name: "Sent" })).toBeTruthy();
    expect(answers()).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS / 2));
    resize(1200);
    expect(screen.queryByRole("dialog", { name: "Side panel" })).toBeNull();
    const column = screen.getByRole("complementary", { name: "Side panel" });
    expect(
      within(column)
        .getByRole("tab", { name: /Questions/u })
        .getAttribute("aria-selected"),
    ).toBe("true");
    expect(screen.getByRole("toolbar", { name: "Sent" })).toBeTruthy();
    resize(800);
    expect(screen.queryByRole("complementary", { name: "Side panel" })).toBeNull();
    expect(screen.getByRole("toolbar", { name: "Sent" })).toBeTruthy();
    expect(answers()).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(ANSWER_HOLD_MS / 2));
    expect(answers()).toMatchObject([
      { body: { data: { region: "eu-west" } }, path: "/api/asks/21/answer" },
    ]);
  });

  it.each([
    "close the reader tab",
    "dismiss the sheet",
    "fold the column",
    "dispose the workspace",
  ])("drops active and queued answers when you %s", async (action) => {
    const { unmount } = renderDock(action === "fold the column" ? 1200 : 800);
    const { send } = await openForm();
    await user().click(send);
    const queued = await fillForm(QUEUED_TITLE);
    const activeBar = screen.getByRole("toolbar", { name: "Sent" });
    const activeUndo = within(activeBar).getByRole("button", { name: "Undo" });
    await user().click(queued.send);
    expect(screen.queryByRole("region", { name: QUEUED_TITLE })).toBeNull();
    expect(await screen.findByText("Nothing waits on you.")).toBeTruthy();
    const sent = screen.getByRole("toolbar", { name: "Sent" });
    expect(within(sent).getByRole("button", { name: "Undo" })).toBe(activeUndo);
    expect(answers()).toEqual([]);
    if (action === "dispose the workspace") {
      unmount();
    } else if (action === "close the reader tab") {
      const questions = screen.getByRole("tab", { name: /Questions/u });
      questions.focus();
      await user().keyboard("{Delete}");
      expect(screen.queryByRole("tab", { name: /Questions/u })).toBeNull();
    } else if (action === "fold the column") {
      await user().click(screen.getByRole("button", { name: "Hide panel" }));
    } else {
      await user().click(screen.getByRole("button", { name: "Close" }));
      expect(screen.queryByRole("dialog", { name: "Side panel" })).toBeNull();
    }
    expect(screen.queryByRole("toolbar", { name: "Sent" })).toBeNull();
    await passHold();
    expect(answers()).toEqual([]);

    if (action === "dispose the workspace") {
      renderDock(800);
    }
    await user().click(await screen.findByRole("button", { name: "Open questions list" }));
    const list = await screen.findByRole("list", { name: "Questions" });
    expect(within(list).getByRole("button", { name: new RegExp(TITLE, "u") })).toBeTruthy();
    expect(within(list).getByRole("button", { name: new RegExp(QUEUED_TITLE, "u") })).toBeTruthy();
  });

  it.each([800, 1200])(
    "keeps Undo answer reachable after selecting Dashboard at %i px",
    async (width) => {
      renderDock(width);
      const { send } = await openForm();
      act(() => {
        postNotice({
          area: "Tests",
          kind: "success",
          title: "Another change",
          undo: { ms: Infinity, run: vi.fn() },
        });
      });
      const questions = screen.getByRole("tabpanel", { name: /Questions/u });
      await user().click(send);
      const dashboard = screen.getByRole("tab", { name: "Dashboard" });
      await user().click(dashboard);
      expect(dashboard.getAttribute("aria-selected")).toBe("true");
      const undoAnswer = screen.getByRole("button", { name: "Undo answer" });
      // The test DOM does not load Tailwind's `hidden` rule; the old control stayed inside this hidden tab.
      expect(questions.contains(undoAnswer)).toBe(false);
      expect(screen.getByRole("toolbar", { name: "Another change" })).toBeTruthy();
      await user().click(undoAnswer);
      await passHold();
      expect(answers()).toEqual([]);

      await user().click(screen.getByRole("tab", { name: /Questions/u }));
      expect(screen.getByRole("toolbar", { name: "Another change" })).toBeTruthy();
      await user().click(screen.getByRole("button", { name: "Back to Questions" }));
      expect(await screen.findByRole("button", { name: new RegExp(TITLE, "u") })).toBeTruthy();
    },
  );

  it.each(["closes", "stays open"] as const)(
    "handles the waiting answer after its dock %s and unrelated Undo frees the slot",
    async (dock) => {
      const { unmount } = renderDock(1100);
      const { send } = await openForm();
      const undoOther = vi.fn();
      act(() => {
        postNotice({
          area: "Tests",
          kind: "success",
          title: "Another change",
          undo: { ms: Infinity, run: undoOther },
        });
      });
      const otherBar = screen.getByRole("toolbar", { name: "Another change" });
      const unrelatedUndo = within(otherBar).getByRole("button", { name: "Undo" });
      await user().click(send);
      expect(screen.queryByRole("region", { name: TITLE })).toBeNull();
      expect(await screen.findByRole("region", { name: QUEUED_TITLE })).toBeTruthy();
      expect(screen.queryByRole("toolbar", { name: "Sent" })).toBeNull();
      expect(screen.getByRole("button", { name: "Undo answer" })).toBeTruthy();
      expect(
        within(screen.getByRole("toolbar", { name: "Another change" })).getByRole("button", {
          name: "Undo",
        }),
      ).toBe(unrelatedUndo);
      expect(answers()).toEqual([]);

      if (dock === "closes") {
        unmount();
        render(<FloatingWork />);
      }
      const occupiedBar = screen.getByRole("toolbar", { name: "Another change" });
      await user().click(within(occupiedBar).getByRole("button", { name: "Undo" }));
      expect(undoOther).toHaveBeenCalledOnce();
      expect(screen.queryByRole("button", { name: "Undo answer" })).toBeNull();

      if (dock === "closes") {
        expect(screen.queryByRole("toolbar", { name: "Sent" })).toBeNull();
      } else {
        const answerBar = screen.getByRole("toolbar", { name: "Sent" });
        await user().click(within(answerBar).getByRole("button", { name: "Undo" }));
        expect(screen.queryByRole("toolbar", { name: "Sent" })).toBeNull();
        await user().click(screen.getByRole("button", { name: "Back to Questions" }));
        const restored = await screen.findByRole("button", { name: /Which region for the index/u });
        expect(restored).toBeTruthy();
      }
      await passHold();
      expect(answers()).toEqual([]);
    },
  );
});
