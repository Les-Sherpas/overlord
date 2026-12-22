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

function draw(alerts: readonly Alert[]) {
  render(
    <Ctx value={CTX}>
      <Alerts alerts={alerts} main="Lead" now={NOW} readAt={NOW - 4_000} />
    </Ctx>,
  );
  return screen.getByRole("region", { name: "Alerts" });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});
