import type { McpServer } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  EMPTY_MCP_SERVER_FORM,
  loginAction,
  loginFailure,
  mcpServerBody,
  pairsOf,
  serverStatus,
  serverTarget,
  splitArgs,
  toolsCount,
} from "./mcpServers";

const base: McpServer = {
  args: [],
  checking: false,
  enabled: true,
  envNames: [],
  headerNames: [],
  loginable: false,
  managed: false,
  name: "x",
  state: "mounted",
  transport: "stdio",
};

describe("the add form's request", () => {
  it("splits arguments on spaces and keeps a quoted run whole", () => {
    expect(splitArgs(`-y  "@scope/pkg name" 'a b' c`)).toEqual([
      "-y",
      "@scope/pkg name",
      "a b",
      "c",
    ]);
  });

  it("builds a stdio server from its command, arguments, directory and KEY=value lines", () => {
    const made = mcpServerBody({
      ...EMPTY_MCP_SERVER_FORM,
      args: "-y pkg",
      command: " npx ",
      cwd: "/work",
      env: "A=1\n\nB = two=2",
      name: " docs ",
    });
    expect(made).toEqual({
      body: {
        args: ["-y", "pkg"],
        command: "npx",
        cwd: "/work",
        env: { A: "1", B: "two=2" },
        name: "docs",
        transport: "stdio",
      },
    });
  });

  it("builds an HTTP server with its headers and the token it was given", () => {
    expect(
      mcpServerBody({
        ...EMPTY_MCP_SERVER_FORM,
        headers: "X-Team: a: b",
        name: "api",
        token: " tok ",
        transport: "http",
        url: "https://x.test/mcp",
      }),
    ).toEqual({
      body: {
        headers: { "X-Team": "a: b" },
        name: "api",
        token: "tok",
        transport: "http",
        url: "https://x.test/mcp",
      },
    });
  });

  it("says what is missing or malformed before anything is sent", () => {
    const form = { ...EMPTY_MCP_SERVER_FORM, name: "n" };
    expect(mcpServerBody({ ...form, name: " " })).toEqual({ error: "Name the server." });
    expect(mcpServerBody(form)).toEqual({ error: "Give the command that starts the server." });
    expect(mcpServerBody({ ...form, command: "x", env: "oops" })).toEqual({
      error: "“oops” is not KEY=value.",
    });
    expect(mcpServerBody({ ...form, transport: "http" })).toEqual({
      error: "Give the server's URL.",
    });
    expect(mcpServerBody({ ...form, headers: "no colon", transport: "http", url: "u" })).toEqual({
      error: "“no colon” is not Name: value.",
    });
    expect(pairsOf("=v", "=")).toEqual({ bad: "=v" });
  });
});

describe("what a server shows", () => {
  it("shows its URL, or its command line", () => {
    expect(serverTarget({ ...base, command: "npx", args: ["-y", "pkg"] })).toBe("npx -y pkg");
    expect(serverTarget({ ...base, transport: "http", url: "https://x.test" })).toBe(
      "https://x.test",
    );
  });

  it("dots a mounted server green, a fault red with omp's words, a server switched off grey", () => {
    expect(serverStatus({ ...base, state: "mounted" })).toEqual({
      label: "Mounted",
      tone: "up",
      word: "Mounted",
    });
    expect(serverStatus({ ...base, error: "HTTP 502 Bad Gateway", state: "error" })).toEqual({
      label: "Not mounted: HTTP 502 Bad Gateway",
      tone: "down",
      word: "Not mounted",
    });
    expect(serverStatus({ ...base, state: "error" })).toEqual({
      label: "Not mounted: error",
      tone: "down",
      word: "Not mounted",
    });
    expect(serverStatus({ ...base, state: "needs-login" })).toEqual({
      label: "Not mounted: login needed",
      tone: "down",
      word: "Login needed",
    });
    expect(
      serverStatus({
        ...base,
        login: { error: "OAuth flow timed out", since: 1, state: "failed" },
        state: "needs-login",
      }),
    ).toEqual({
      label: "Not mounted: login failed: OAuth flow timed out",
      tone: "down",
      word: "Login failed",
    });
    expect(serverStatus({ ...base, enabled: false, state: "disabled" })).toEqual({
      label: "Off: switched off, not mounted",
      tone: "off",
      word: "Off",
    });
    expect(serverStatus({ ...base, checking: true, state: "checking" })).toEqual({
      label: "Checking…",
      tone: "pending",
      word: "Checking…",
    });
  });

  it("counts the tools on every row, a dash until omp has listed them", () => {
    expect(toolsCount(base)).toBe("— tools");
    expect(toolsCount({ ...base, tools: 0 })).toBe("0 tools");
    expect(toolsCount({ ...base, tools: 1 })).toBe("1 tool");
    expect(toolsCount({ ...base, tools: 12 })).toBe("12 tools");
  });

  it("offers a login button only when a login is needed or failed, else Log in again in the menu", () => {
    const http: McpServer = { ...base, loginable: true, transport: "http", url: "https://x.test" };
    expect(loginAction(base, null)).toBeNull();
    expect(loginAction(http, null)).toBe("log-in-again");
    expect(loginAction({ ...http, state: "error" }, null)).toBe("log-in-again");
    expect(loginAction({ ...http, state: "needs-login" }, null)).toBe("log-in");
    expect(loginAction(http, "OAuth flow timed out")).toBe("log-in");
  });

  it("shows a login's failure from this page first, else overlordd's, and none of overlordd's while a login waits", () => {
    const failed: McpServer = {
      ...base,
      login: { error: "OAuth flow timed out", since: 1, state: "failed" },
    };
    const waiting: McpServer = {
      ...base,
      login: { paste: true, since: 2, state: "waiting", url: "https://as.test/a" },
    };
    expect(loginFailure(failed, undefined)).toBe("OAuth flow timed out");
    expect(loginFailure(failed, "no omp")).toBe("no omp");
    expect(loginFailure(waiting, undefined)).toBeNull();
    expect(loginFailure(waiting, "That address belongs to another login")).toBe(
      "That address belongs to another login",
    );
    expect(loginFailure(base, undefined)).toBeNull();
  });
});
