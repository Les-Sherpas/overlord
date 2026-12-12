import type { SessionStatus } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { notReady } from "./notReady";

const running: SessionStatus = {
  asks: [],
  compacting: false,
  context: null,
  main: false,
  profile: null,
  ready: true,
  running: true,
  session: "Ann",
  session_file: null,
  workspace: "/test/workspace",
  working: false,
};

describe("notReady", () => {
  const stopped = "Ann stopped, so nothing can be sent. You can still write a draft.";
  it.each([
    { name: "a status still loading", args: { status: undefined }, said: "Reading Ann's status…" },
    { name: "a session with no process", args: { status: null }, said: stopped },
    {
      name: "a process that has exited",
      args: { status: { ...running, running: false } },
      said: stopped,
    },
    {
      name: "a session still starting",
      args: { status: { ...running, ready: false } },
      said: "Ann is starting; it takes messages once it is ready.",
    },
    { name: "a session that runs and is ready", args: { status: running }, said: null },
  ])("says why for $name", ({ args, said }) => {
    expect(notReady("Ann", args.status, null)).toBe(said);
  });

  it("says why the status could not be read, ahead of what an earlier read held", () => {
    expect(notReady("Ann", running, new Error("boom"))).toBe(
      "Can't read Ann's status: boom. Retrying every few seconds.",
    );
  });
});
