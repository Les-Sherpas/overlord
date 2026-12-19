/**
 * The words the consent dialog shows for a plugin's permissions and omp components (README section 5). What the grants
 * allow is `@overlord/plugin-sdk/grants`. Pure: permissions and components arrive as arguments.
 */
import type { Components, Permission } from "@overlord/api/client/types.gen";

export type ConsentTier = "Workspace, read" | "Conversations" | "Act" | "Outside Overlord";

export type ConsentContent = {
  /** Non-empty tiers in README order, each with one line per permission (or per GitHub account). */
  readonly tiers: readonly { readonly tier: ConsentTier; readonly lines: readonly string[] }[];
  /** What the plugin's package gives omp's sessions, one line each. */
  readonly components: readonly string[];
  /** Said once under the components; empty when there are none. */
  readonly componentsNote: string;
};

export const COMPONENTS_NOTE =
  "These run in omp, unsandboxed: omp loads them into your sessions with its own trust model.";

const TIER_ORDER: readonly ConsentTier[] = [
  "Workspace, read",
  "Conversations",
  "Act",
  "Outside Overlord",
];

function lineOf(permission: Permission): { tier: ConsentTier; lines: string[] } {
  switch (permission.kind) {
    case "sessions.read":
      return { lines: ["Read your sessions in this workspace"], tier: "Workspace, read" };
    case "tickets.read":
      return { lines: ["Read your tickets in this workspace"], tier: "Workspace, read" };
    case "pins.read":
      return { lines: ["Read your Brief in this workspace"], tier: "Workspace, read" };
    case "asks.read":
      return {
        lines: ["Read the questions your sessions wait on in this workspace"],
        tier: "Workspace, read",
      };
    case "todos.read":
      return { lines: ["Read your messages in this workspace"], tier: "Workspace, read" };
    case "artifacts.read":
      return { lines: ["Read your artifacts in this workspace"], tier: "Workspace, read" };
    case "ecluse.read":
      return {
        lines: ["Read the merge queue écluse for this workspace's repositories"],
        tier: "Workspace, read",
      };
    case "transcript.read":
      return {
        lines: [
          permission.sessions === "main"
            ? "Read what the main session says and does, live"
            : "Read what any session says and does, live",
        ],
        tier: "Conversations",
      };
    case "pins.write":
      return { lines: ["Mark Brief items done"], tier: "Act" };
    case "chat.cite":
      return { lines: ["Put citations in your message box"], tier: "Act" };
    case "github.read":
      return {
        lines:
          permission.owners === "any"
            ? ["Read anything every GitHub account Overlord has can read"]
            : permission.owners.map((owner) => `Read anything GitHub account ${owner} can read`),
        tier: "Outside Overlord",
      };
    case "files.read":
      return {
        lines: [`Read these files on this Mac: ${permission.paths.join(", ")}`],
        tier: "Outside Overlord",
      };
    case "network":
      return {
        lines: [
          `Send requests to and load content from ${permission.origins.join(", ")}: data this plugin reads can be sent there`,
        ],
        tier: "Outside Overlord",
      };
    case "links":
      return {
        lines: [
          `Open pages on ${permission.origins.join(", ")}: data this plugin reads can be put in the address`,
        ],
        tier: "Outside Overlord",
      };
  }
}

function componentLines(components: Components): string[] {
  const servers = components.mcp_servers.map((server) => {
    const target = server.url ?? [server.command, ...(server.args ?? [])].filter(Boolean).join(" ");
    return `MCP server ${server.name} (${server.transport}): ${target}`;
  });
  return [...components.skills.map((skill) => `Skill ${skill}`), ...servers];
}

/** The consent dialog's content for `permissions` and the omp `components` of a plugin. */
export function consentLines(
  permissions: readonly Permission[],
  components: Components,
): ConsentContent {
  const lines = permissions.map(lineOf);
  const tiers = TIER_ORDER.map((tier) => ({
    lines: lines.filter((line) => line.tier === tier).flatMap((line) => line.lines),
    tier,
  })).filter((entry) => entry.lines.length > 0);
  const inOmp = componentLines(components);
  return { components: inOmp, componentsNote: inOmp.length === 0 ? "" : COMPONENTS_NOTE, tiers };
}
