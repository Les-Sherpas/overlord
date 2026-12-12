import type { Skill } from "@overlord/api/client/types.gen";
import type { MarketplaceView } from "@overlord/api/plugins/query";
import { describe, expect, it } from "vitest";
import { fromMarketplaces, marketplaceProvides, skillMarketplaceCount } from "./marketplaces";

const marketplace = (name: string, plugins: MarketplaceView["plugins"]): MarketplaceView => ({
  name,
  overlord: false,
  plugins,
  source: `acme-labs/${name}`,
  takes_token: true,
  token: null,
});

const plugin = (
  name: string,
  mcp: readonly string[] | null,
  enabled = true,
): MarketplaceView["plugins"][number] => ({
  id: `${name}@toolbox`,
  installed: mcp === null ? null : { enabled, mcp_servers: [...mcp], version: "1.0.0" },
  name,
});

const skill = (name: string, source: string | null): Skill => ({
  description: "",
  enabled: true,
  name,
  source,
});

describe("marketplaceProvides", () => {
  it("names the plugins and how many are installed, the skills from it, and its MCP servers once each", () => {
    const toolbox = marketplace("toolbox", [
      plugin("a", ["tracker", "docs"]),
      plugin("b", ["docs"]),
      plugin("c", null),
    ]);
    expect(
      marketplaceProvides(toolbox, [
        skill("x", "toolbox"),
        skill("y", "toolbox"),
        skill("z", null),
      ]),
    ).toBe("3 plugins, 2 installed · 2 skills · 2 MCP servers (docs, tracker)");
  });

  it("says none installed and leaves out skills and MCP servers it does not bring", () => {
    expect(marketplaceProvides(marketplace("m", [plugin("a", null)]), [])).toBe(
      "1 plugin, none installed",
    );
  });

  it("says apart, as off, the MCP servers only plugins turned off bring", () => {
    const toolbox = marketplace("toolbox", [
      plugin("a", ["tracker"]),
      plugin("b", ["tracker", "docs", "wiki"], false),
    ]);
    expect(marketplaceProvides(toolbox, [])).toBe(
      "2 plugins, 2 installed · 1 MCP server (tracker) · 2 MCP servers off (docs, wiki)",
    );
  });

  it("counts no MCP server as on when every plugin bringing one is turned off", () => {
    expect(marketplaceProvides(marketplace("m", [plugin("a", ["docs"], false)]), [])).toBe(
      "1 plugin, 1 installed · 1 MCP server off (docs)",
    );
  });

  it("says no plugin for an empty catalog, and counts no skill before the skills are read", () => {
    expect(marketplaceProvides(marketplace("m", []), undefined)).toBe("No plugin");
  });
});

describe("fromMarketplaces", () => {
  it("counts the marketplaces in words", () => {
    expect(fromMarketplaces(0)).toBe("From no marketplace");
    expect(fromMarketplaces(1)).toBe("From 1 marketplace");
    expect(fromMarketplaces(3)).toBe("From 3 marketplaces");
  });
});

describe("skillMarketplaceCount", () => {
  it("counts only the marketplaces a loaded skill names as its source", () => {
    const known = [
      marketplace("toolbox", []),
      marketplace("overlord", []),
      marketplace("idle", []),
    ];
    const skills = [
      skill("a", "toolbox"),
      skill("b", "toolbox"),
      skill("c", "overlord"),
      skill("d", "~/.agents/skills"),
      skill("e", null),
    ];
    expect(skillMarketplaceCount(skills, known)).toBe(2);
  });

  it("matches omp's marketplace name exactly, never the repository or another spelling of it", () => {
    const known = [marketplace("toolbox", [])];
    expect(skillMarketplaceCount([skill("a", "acme-labs/toolbox")], known)).toBe(0);
    expect(skillMarketplaceCount([skill("a", "Toolbox")], known)).toBe(0);
    expect(skillMarketplaceCount([skill("a", "toolbox")], known)).toBe(1);
  });
});
