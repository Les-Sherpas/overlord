import { describe, expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { closeTerminal, openTerminal, terminalSocketPath } from "./terminal";

const SIZE = { cols: 100, rows: 30 };

describe("the terminal calls", () => {
  it("opens a ticket's terminal with its place and window, and answers where it started", async () => {
    const calls = serve({
      "POST /api/terminals": () => ({ cwd: "/w/fix-login", id: "ab12", title: "fix-login" }),
    });
    const opened = await openTerminal("/p", { ticket: "fix-login" }, SIZE);
    expect(opened).toEqual({ cwd: "/w/fix-login", id: "ab12", title: "fix-login" });
    expect(calls[0]?.body).toEqual({ cols: 100, project: "/p", rows: 30, ticket: "fix-login" });
  });

  it("opens the workspace's home when no place is named", async () => {
    const calls = serve({
      "POST /api/terminals": () => ({ cwd: "/h", id: "cd34", title: "overlord" }),
    });
    await openTerminal("/p", {}, SIZE);
    expect(calls[0]?.body).toEqual({ cols: 100, project: "/p", rows: 30 });
  });

  it("throws overlordd's refusal, so no tab opens", async () => {
    serve({
      "POST /api/terminals": () =>
        Response.json({ error: "only the user's web session opens a terminal" }, { status: 409 }),
    });
    await expect(openTerminal("/p", {}, SIZE)).rejects.toBeDefined();
  });

  it("closes a shell by id, and a shell that already ended is no failure", async () => {
    const calls = serve({
      "DELETE /api/terminals/:id": () => Response.json({ error: "it ended" }, { status: 404 }),
    });
    await expect(closeTerminal("ab12")).resolves.toBeUndefined();
    expect(calls[0]?.path).toBe("/api/terminals/ab12");
  });

  it("throws a refusal other than an ended shell, so the tab can say the shell lives on", async () => {
    serve({
      "DELETE /api/terminals/:id": () =>
        Response.json({ error: "only the user's web session opens a terminal" }, { status: 409 }),
    });
    await expect(closeTerminal("ab12")).rejects.toBeDefined();
  });

  it("names the socket under the API", () => {
    expect(terminalSocketPath("a/b")).toBe("/api/terminals/a%2Fb/socket");
  });
});
