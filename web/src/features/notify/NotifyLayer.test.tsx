import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { notifications, postFailure, postNotice } from "@/lib/notify";
import { posted } from "@/test/notices";
import { NotifyLayer } from "./NotifyLayer";
import { NoPopUpOverChat } from "./PopUp";
import { WorkSlot } from "./WorkSlot";

const signOutFailed = () =>
  postFailure("Couldn't sign out", "The network dropped the request.", { area: "Account" });

function workView(host: "floating" | "composer" | "modal") {
  return (
    <>
      <section aria-label="Composer">{host === "floating" ? null : <WorkSlot />}</section>
      {host === "modal" ? (
        <section aria-label="Modal workspace">
          <WorkSlot preferred />
        </section>
      ) : null}
      <NotifyLayer />
    </>
  );
}

describe("what pops up", () => {
  it("shows a failure the owner caused as an alert, with its kind line, title and body", () => {
    render(<NotifyLayer />);
    act(() => void signOutFailed());
    const popup = screen.getByRole("alert");
    expect(within(popup).getByText("Failed · Account")).toBeTruthy();
    expect(within(popup).getByText("Couldn't sign out")).toBeTruthy();
    expect(within(popup).getByText("The network dropped the request.")).toBeTruthy();
    expect(popup.getAttribute("data-kind")).toBe("error");
  });

  it("pops nothing over the main session's chat, and shows what waited once the chat is left", async () => {
    const chat = render(<NoPopUpOverChat />);
    render(<NotifyLayer />);
    act(() => void signOutFailed());
    expect(screen.queryByRole("alert")).toBeNull();
    // Escape has no pop-up to dismiss while none shows: the failure is still there once the chat is gone.
    await userEvent.keyboard("{Escape}");
    chat.unmount();
    expect(within(screen.getByRole("alert")).getByText("Couldn't sign out")).toBeTruthy();
  });

  it("keeps quiet for a warning, an FYI from an agent, a system failure and a success", () => {
    render(<NotifyLayer />);
    act(() => {
      postNotice({ area: "Chat", kind: "warning", title: "Answer copied, not sent" });
      postNotice({ area: "App", cause: "system", kind: "error", title: "Background job failed" });
      postNotice({ area: "PRs", cause: "agent", kind: "info", title: "Opened PR #1204" });
      postNotice({ area: "Files", kind: "success", title: "Summarised" });
    });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(posted().filter((e) => e.notice.kind !== "success")).toHaveLength(3);
  });

  it("shows one pop-up for a burst and counts the others, the next one coming after a dismiss", async () => {
    render(<NotifyLayer />);
    act(() => {
      postNotice({ area: "Chat", kind: "info", title: "Opened PR #1204" });
      postFailure("Couldn't copy the path", "", { area: "Files" });
      postFailure("Couldn't sign out", "", { area: "Account" });
      postNotice({ area: "Chat", kind: "warning", title: "Answer copied, not sent" });
    });
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByText("Couldn't copy the path")).toBeTruthy();
    expect(screen.getByRole("button", { name: "+1 more" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /Dismiss Couldn't copy the path/u }));
    expect(screen.getByText("Couldn't sign out")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /more$/u })).toBeNull();
    const kept = posted().find((e) => e.notice.title === "Couldn't copy the path");
    expect(kept).toMatchObject({ live: false, read: true });
  });

  it("shows the same failure again as one pop-up with its count, not a second one", () => {
    render(<NotifyLayer />);
    act(() => {
      signOutFailed();
      signOutFailed();
      signOutFailed();
    });
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByRole("alert").textContent).toContain("×3");
  });

  it("keeps a raw reason behind Details rather than in the body", () => {
    render(<NotifyLayer />);
    act(() => {
      postFailure("Couldn't pause merge-guard", "409 Conflict\nslot #452 is called", {
        area: "Settings",
      });
    });
    const popup = screen.getByRole("alert");
    expect(within(popup).getByText("Details")).toBeTruthy();
    expect(within(popup).getByText(/slot #452 is called/u)).toBeTruthy();
  });
});

describe("Escape", () => {
  it("closes the pop-up showing and keeps it in the centre, leaving the rest queued", async () => {
    render(<NotifyLayer />);
    act(() => {
      signOutFailed();
      postFailure("Couldn't copy the path", "", { area: "Files" });
    });
    await userEvent.keyboard("{Escape}");
    expect(screen.getByText("Couldn't copy the path")).toBeTruthy();
    expect(screen.queryByText("Couldn't sign out")).toBeNull();
    expect(posted()).toHaveLength(2);
  });

  it("is left to an open dialog", async () => {
    render(
      <>
        <div role="dialog" />
        <NotifyLayer />
      </>,
    );
    act(() => void signOutFailed());
    await userEvent.keyboard("{Escape}");
    expect(screen.getByRole("alert")).toBeTruthy();
  });
});

describe("the work lines", () => {
  beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));
  afterEach(() => vi.useRealTimers());

  it("offers Undo for its window, and runs it", async () => {
    const undone: string[] = [];
    render(<NotifyLayer />);
    act(() => {
      postNotice({
        area: "Todos",
        body: "Ask Clément",
        kind: "success",
        title: "Marked done",
        undo: { ms: 10_000, run: () => undone.push("undo") },
      });
    });
    const bar = screen.getByRole("toolbar", { name: "Marked done" });
    expect(bar.textContent).toContain("Marked done");
    await userEvent
      .setup({ advanceTimers: vi.advanceTimersByTime })
      .click(within(bar).getByRole("button", { name: "Undo" }));
    expect(undone).toEqual(["undo"]);
    expect(posted()).toEqual([]);
  });

  it("lets the Undo lapse after its window and keeps the change in the centre, read", () => {
    render(<NotifyLayer />);
    act(() => {
      postNotice({
        area: "Todos",
        kind: "success",
        title: "Marked done",
        undo: { ms: 10_000, run: () => undefined },
      });
    });
    act(() => void vi.advanceTimersByTime(9_900));
    expect(screen.queryByRole("button", { name: "Undo" })).not.toBeNull();
    act(() => void vi.advanceTimersByTime(200));
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    expect(posted()[0]).toMatchObject({ live: false, read: true });
  });

  it("holds the Undo while the pointer is over it, and resumes with the time left", async () => {
    render(<NotifyLayer />);
    act(() => {
      postNotice({
        area: "Todos",
        kind: "success",
        title: "Marked done",
        undo: { ms: 10_000, run: () => undefined },
      });
    });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    act(() => void vi.advanceTimersByTime(6_000));
    await user.hover(screen.getByRole("button", { name: "Undo" }));
    act(() => void vi.advanceTimersByTime(60_000));
    expect(screen.queryByRole("button", { name: "Undo" })).not.toBeNull();
    await user.unhover(screen.getByRole("button", { name: "Undo" }));
    act(() => void vi.advanceTimersByTime(3_900));
    expect(screen.queryByRole("button", { name: "Undo" })).not.toBeNull();
    act(() => void vi.advanceTimersByTime(200));
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("shows a success the owner caused as a receipt for 1.2 s and does not keep it", () => {
    render(<NotifyLayer />);
    act(() => void postNotice({ area: "Chat", kind: "success", title: "Summarised" }));
    expect(screen.getByTestId("notify-receipt").textContent).toContain("Summarised");
    act(() => void vi.advanceTimersByTime(1_300));
    expect(screen.queryByTestId("notify-receipt")).toBeNull();
    expect(posted()).toEqual([]);
  });

  it("expires a receipt on schedule even after moving through the composer", () => {
    const mounted = render(workView("floating"));
    act(() => void postNotice({ area: "Files", kind: "success", title: "Path copied" }));
    act(() => void vi.advanceTimersByTime(600));
    mounted.rerender(workView("composer"));
    const host = screen.getByRole("region", { name: "Composer" });
    expect(within(host).getByTestId("notify-receipt")).toBe(screen.getByTestId("notify-receipt"));
    act(() => void vi.advanceTimersByTime(300));
    mounted.rerender(workView("floating"));
    expect(within(host).queryByTestId("notify-receipt")).toBeNull();
    act(() => void vi.advanceTimersByTime(200));
    expect(screen.getByTestId("notify-receipt")).toBeTruthy();
    act(() => void vi.advanceTimersByTime(150));
    expect(screen.queryByTestId("notify-receipt")).toBeNull();
  });

  it("gives a repeated receipt a new display window", () => {
    render(<NotifyLayer />);
    const copied = { area: "Files", kind: "success", title: "Path copied" } as const;
    act(() => void postNotice(copied));
    act(() => void vi.advanceTimersByTime(900));
    act(() => void postNotice(copied));
    act(() => void vi.advanceTimersByTime(950));
    expect(screen.getByTestId("notify-receipt").textContent).toContain("Path copied ×2");
    act(() => void vi.advanceTimersByTime(350));
    expect(screen.queryByTestId("notify-receipt")).toBeNull();
  });

  it("moves a paused Undo with the time it had left", async () => {
    const mounted = render(workView("composer"));
    act(() => {
      postNotice({
        area: "Todos",
        kind: "success",
        title: "Marked done",
        undo: { ms: 10_000, run: () => undefined },
      });
    });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    act(() => void vi.advanceTimersByTime(6_000));
    await user.hover(screen.getByRole("button", { name: "Undo" }));
    act(() => void vi.advanceTimersByTime(60_000));
    mounted.rerender(workView("floating"));
    act(() => void vi.advanceTimersByTime(3_900));
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
    act(() => void vi.advanceTimersByTime(200));
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
  });

  it("keeps the fixed Undo deadline across hosts, including the preferred modal", async () => {
    const run = vi.fn();
    const mounted = render(workView("floating"));
    const expiresAt = Date.now() + 6_000;
    act(() => void vi.advanceTimersByTime(1_000));
    act(() => {
      postNotice({
        area: "Answers",
        kind: "success",
        title: "Sending answer",
        undo: { expiresAt, ms: 6_000, run },
      });
    });
    act(() => void vi.advanceTimersByTime(2_000));
    mounted.rerender(workView("composer"));
    act(() => void vi.advanceTimersByTime(1_000));
    mounted.rerender(workView("modal"));
    const modal = screen.getByRole("region", { name: "Modal workspace" });
    const undo = within(modal).getByRole("button", { name: "Undo" });
    await userEvent.setup({ advanceTimers: vi.advanceTimersByTime }).tab();
    expect(document.activeElement).toBe(undo);
    expect(screen.getAllByRole("button", { name: "Undo" })).toEqual([undo]);
    act(() => void vi.advanceTimersByTime(1_900));
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
    act(() => void vi.advanceTimersByTime(200));
    expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
    expect(run).not.toHaveBeenCalled();
  });

  it("draws work in flight as a line that its outcome replaces in place", () => {
    render(<NotifyLayer />);
    let id = 0;
    act(() => {
      id = postNotice({ area: "Settings", kind: "loading", title: "Pausing merge-guard…" });
    });
    expect(screen.getByTestId("notify-progress").textContent).toContain("Pausing merge-guard…");
    act(() => notifications.update(id, { kind: "success", title: "Paused merge-guard" }));
    expect(screen.queryByText("Pausing merge-guard…")).toBeNull();
    expect(screen.getByTestId("notify-receipt").textContent).toContain("Paused merge-guard");
  });

  it("tells a screen reader of a repeated failure assertively and of a receipt politely, once each", () => {
    const { container } = render(<NotifyLayer />);
    act(() => {
      postNotice({ area: "Chat", kind: "success", title: "Summarised" });
    });
    const polite = container.querySelector('[aria-live="polite"]');
    const assertive = container.querySelector('[aria-live="assertive"]');
    expect(polite?.textContent).toContain("Summarised");
    expect(assertive?.textContent).toBe("");
    act(() => {
      postFailure("Ship it failed", "", { area: "Chat" });
      postFailure("Ship it failed", "", { area: "Chat" });
    });
    expect(assertive?.textContent).toContain("Failed: Ship it failed, 2 times.");
    expect(polite?.textContent).toBe("");
  });
});
