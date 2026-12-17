import { describe, expect, it } from "vitest";
import { componentsNote, consentLines } from "./consent";

const NO_COMPONENTS = { mcp_servers: [], skills: [] };

describe("consentLines", () => {
  it("says nothing for a plugin that asks for nothing", () => {
    expect(consentLines([], NO_COMPONENTS, {})).toEqual({
      components: [],
      componentsNote: "",
      tiers: [],
    });
  });

  it("groups lines by tier in the README's order, one per kind, with exact scopes", () => {
    const content = consentLines(
      [
        { kind: "links", origins: ["https://github.com", "https://example.org"] },
        { kind: "chat.cite" },
        { kind: "transcript.read", sessions: "main" },
        { kind: "sessions.read" },
        { kind: "files.read", paths: ["~/a-toi.md", "/etc/hosts"] },
        { kind: "pins.write" },
        { kind: "network", origins: ["https://avatars.githubusercontent.com"] },
        { kind: "github.read", owners: ["Les-Sherpas", "octocat"] },
        { kind: "transcript.read", sessions: "any" },
      ],
      NO_COMPONENTS,
      {},
    );
    expect(content.tiers).toEqual([
      { lines: ["Read your sessions in this workspace"], tier: "Workspace, read" },
      {
        lines: [
          "Read what the main session says and does, live",
          "Read what any session says and does, live",
        ],
        tier: "Conversations",
      },
      {
        lines: ["Put citations in your message box", "Mark Brief items done"],
        tier: "Act",
      },
      {
        lines: [
          "Open pages on https://github.com, https://example.org: data this plugin reads can be put in the address",
          "Read these files on this Mac: ~/a-toi.md, /etc/hosts",
          "Send requests to and load content from https://avatars.githubusercontent.com: data this plugin reads can be sent there",
          "Read anything GitHub account Les-Sherpas can read",
          "Read anything GitHub account octocat can read",
        ],
        tier: "Outside Overlord",
      },
    ]);
  });

  it("words every workspace read, and GitHub 'any' as every account Overlord has", () => {
    const content = consentLines(
      [
        { kind: "tickets.read" },
        { kind: "pins.read" },
        { kind: "asks.read" },
        { kind: "todos.read" },
        { kind: "artifacts.read" },
        { kind: "github.read", owners: "any" },
      ],
      NO_COMPONENTS,
      { ticket: { many: "tickets", one: "ticket" } },
    );
    expect(content.tiers.map((entry) => entry.lines)).toEqual([
      [
        "Read your tickets in this workspace",
        "Read your Brief in this workspace",
        "Read the questions your sessions wait on in this workspace",
        "Read your messages in this workspace",
        "Read your artifacts in this workspace",
      ],
      ["Read anything every GitHub account Overlord has can read"],
    ]);
  });

  it("names the omp components, with how each MCP server starts, and says they are unsandboxed", () => {
    const content = consentLines(
      [],
      {
        mcp_servers: [
          { args: ["-y", "@scope/docs"], command: "npx", name: "docs", transport: "stdio" },
          { args: [], name: "remote", transport: "http", url: "https://mcp.example.org/sse" },
          { name: "bare", transport: "stdio", command: "server" },
        ],
        skills: ["review", "brief"],
      },
      {},
    );
    expect(content.components).toEqual([
      "Skill review",
      "Skill brief",
      "MCP server docs (stdio): npx -y @scope/docs",
      "MCP server remote (http): https://mcp.example.org/sse",
      "MCP server bare (stdio): server",
    ]);
    expect(content.componentsNote).toBe(componentsNote());
  });
});
