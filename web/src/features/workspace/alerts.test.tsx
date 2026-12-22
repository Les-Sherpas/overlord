import { NO_VOCAB } from "@overlord/api/vocab";
import { Ctx } from "@overlord/core/panel/context";
import type { Alert } from "@overlord/core/workspace/alerts";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { Alerts } from "./Alerts";

const stopped: Alert = {
  clears: "Gus runs again",
  detail: null,
  keys: ["pane:Gus"],
  remedy: null,
  sessions: ["Gus"],
  short: "Gus stopped",
  since: null,
  tasks: {},
  what: "stopped",
  why: "",
};

const panel = {
  act: vi.fn(),
  hrefOf: () => "#",
  open: vi.fn(),
  openAsk: vi.fn(),
  project: "/test/workspace",
  prompt: vi.fn(),
  vocab: NO_VOCAB,
};

it("reveals the first phone alert's explanation and system details without unfolding the others", async () => {
  stubMatchMedia(true);
  const host: Alert = {
    ...stopped,
    clears: "memory pressure eases",
    detail: "rss 14.2 GiB of 16 GiB",
    keys: ["host:memory-pressure:1"],
    sessions: [],
    short: "builds paused",
    what: "builds paused",
    why: "memory at 82%: the oldest build keeps running",
  };
  render(
    <Ctx value={panel}>
      <Alerts alerts={[host, stopped]} main="Lead" now={9_000} readAt={5_000} />
    </Ctx>,
  );
  const band = within(screen.getByRole("region", { name: "Alerts" }));
  const first = within(band.getByRole("listitem"));
  const details = first.getByRole("button", { name: "Details" });
  const explanation = "Memory at 82%: the oldest build keeps running.";
  const system = "rss 14.2 GiB of 16 GiB";

  expect(details.getAttribute("aria-expanded")).toBe("false");
  expect(first.getByText(explanation).closest("[hidden]")).not.toBeNull();
  expect(first.getByText(system).closest("[hidden]")).not.toBeNull();
  await userEvent.click(details);
  expect(details.getAttribute("aria-expanded")).toBe("true");
  expect(first.getByText(explanation).closest("[hidden]")).toBeNull();
  expect(first.getByText(system).closest("[hidden]")).toBeNull();
  expect(band.getAllByRole("listitem")).toHaveLength(1);
  expect(band.getByRole("button", { name: "Show every alert" })).toBeTruthy();
  expect(band.getByText("builds paused · Gus stopped")).toBeTruthy();
});

it.each([false, true])(
  "announces a recurring stopped session (other alert present: %s)",
  (other) => {
    const steady: Alert[] = other
      ? [
          {
            ...stopped,
            keys: ["host:paused"],
            sessions: [],
            short: "builds paused",
            what: "builds paused",
          },
        ]
      : [];
    const view = (alerts: readonly Alert[], readAt: number) => (
      <Ctx value={panel}>
        <Alerts alerts={alerts} main={null} now={9_000} readAt={readAt} />
      </Ctx>
    );
    const { container, rerender } = render(view(steady, 1_000));
    const region = container.querySelector('[aria-live="polite"]');
    expect(region?.textContent).toBe("");
    rerender(view([...steady, stopped], 2_000));
    const firstText = region?.textContent;
    expect(firstText).toBe("New alert: Gus stopped");
    const first = region?.firstChild;
    rerender(view([...steady, { ...stopped }], 3_000));
    expect(region?.firstChild).toBe(first);
    expect(region?.textContent).toBe(firstText);
    rerender(view(steady, 4_000));
    expect(region?.textContent).toBe("");
    rerender(view([...steady, stopped], 5_000));
    expect(region?.textContent).toBe("New alert: Gus stopped");
    rerender(view([...steady, { ...stopped, keys: ["new-episode"] }], 6_000));
    expect(region?.textContent).toBe("New alert: Gus stopped\u00a0");
  },
);
