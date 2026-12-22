import { NO_VOCAB } from "@overlord/api/vocab";
import { Ctx } from "@overlord/core/panel/context";
import type { Alert } from "@overlord/core/workspace/alerts";
import { render } from "@testing-library/react";
import { expect, it, vi } from "vitest";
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
    const panel = {
      act: vi.fn(),
      hrefOf: () => "#",
      open: vi.fn(),
      openAsk: vi.fn(),
      project: "/test/workspace",
      prompt: vi.fn(),
      vocab: NO_VOCAB,
    };
    const view = (alerts: readonly Alert[], readAt: number) => (
      <Ctx value={panel}>
        <Alerts alerts={alerts} main={null} now={9_000} readAt={readAt} />
      </Ctx>
    );
    const { container, rerender } = render(view(steady, 1_000));
    const region = container.querySelector('[aria-live="polite"]');
    expect(region?.textContent).toBe("");
    rerender(view([...steady, stopped], 2_000));
    expect(region?.textContent).toBe("New alert: Gus stopped");
    const first = region?.firstChild;
    rerender(view([...steady, { ...stopped }], 3_000));
    expect(region?.firstChild).toBe(first);
    rerender(view(steady, 4_000));
    expect(region?.textContent).toBe("");
    rerender(view([...steady, stopped], 5_000));
    expect(region?.textContent).toBe("New alert: Gus stopped");
    rerender(view([...steady, { ...stopped, keys: ["new-episode"] }], 6_000));
    expect(region?.textContent).toBe("New alert: Gus stopped\u00a0");
  },
);
