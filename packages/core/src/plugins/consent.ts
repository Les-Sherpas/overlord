/**
 * The words the consent dialog shows for a plugin's permissions and omp components (README section 5). What the grants
 * allow is `@overlord/plugin-sdk/grants`. Pure: permissions and components arrive as arguments.
 */
import type { Components, Permission } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";
import { consentText } from "./consent.i18n";

type ConsentTier = "read" | "conversations" | "act" | "outside";

export type ConsentContent = {
  /** Non-empty tiers in README order, each with one line per permission (or per GitHub account). */
  readonly tiers: readonly { readonly tier: string; readonly lines: readonly string[] }[];
  /** What the plugin's package gives omp's sessions, one line each. */
  readonly components: readonly string[];
  /** Said once under the components; empty when there are none. */
  readonly componentsNote: string;
};

export function componentsNote(): string {
  return consentText("componentsNote");
}

const TIER_ORDER: readonly ConsentTier[] = ["read", "conversations", "act", "outside"];

function lineOf(permission: Permission, vocab: Vocab): { tier: ConsentTier; lines: string[] } {
  const workspace = word(vocab, "workspace");
  switch (permission.kind) {
    case "sessions.read":
      return { lines: [consentText("sessions", { workspace })], tier: "read" };
    case "tickets.read":
      return {
        lines: [
          consentText("tickets", { tickets: word(vocab, "ticket", { many: true }), workspace }),
        ],
        tier: "read",
      };
    case "pins.read":
      return { lines: [consentText("pins", { workspace })], tier: "read" };
    case "asks.read":
      return { lines: [consentText("asks", { workspace })], tier: "read" };
    case "todos.read":
      return { lines: [consentText("todos", { workspace })], tier: "read" };
    case "artifacts.read":
      return { lines: [consentText("artifacts", { workspace })], tier: "read" };
    case "ecluse.read":
      return { lines: [consentText("ecluse", { workspace })], tier: "read" };
    case "transcript.read":
      return {
        lines: [
          permission.sessions === "main"
            ? consentText("mainTranscript", { mainSession: word(vocab, "main-session") })
            : consentText("anyTranscript"),
        ],
        tier: "conversations",
      };
    case "pins.write":
      return { lines: [consentText("pinsWrite")], tier: "act" };
    case "chat.cite":
      return { lines: [consentText("cite")], tier: "act" };
    case "github.read":
      return {
        lines:
          permission.owners === "any"
            ? [consentText("githubAny")]
            : permission.owners.map((owner) => consentText("githubOwner", { owner })),
        tier: "outside",
      };
    case "files.read":
      return {
        lines: [consentText("files", { paths: permission.paths.join(", ") })],
        tier: "outside",
      };
    case "network":
      return {
        lines: [consentText("network", { origins: permission.origins.join(", ") })],
        tier: "outside",
      };
    case "links":
      return {
        lines: [consentText("links", { origins: permission.origins.join(", ") })],
        tier: "outside",
      };
  }
}

function tierLabel(tier: ConsentTier, vocab: Vocab): string {
  return tier === "read"
    ? consentText("read", { Workspace: word(vocab, "workspace", { sentence: true }) })
    : consentText(tier);
}

function componentLines(components: Components): string[] {
  const servers = components.mcp_servers.map((server) => {
    const target = server.url ?? [server.command, ...(server.args ?? [])].filter(Boolean).join(" ");
    return consentText("mcpServer", { name: server.name, target, transport: server.transport });
  });
  return [...components.skills.map((skill) => consentText("skill", { name: skill })), ...servers];
}

/** The consent dialog's content for `permissions` and the omp `components` of a plugin. */
export function consentLines(
  permissions: readonly Permission[],
  components: Components,
  vocab: Vocab,
): ConsentContent {
  const lines = permissions.map((permission) => lineOf(permission, vocab));
  const tiers = TIER_ORDER.map((tier) => ({
    lines: lines.filter((line) => line.tier === tier).flatMap((line) => line.lines),
    tier: tierLabel(tier, vocab),
  })).filter((entry) => entry.lines.length > 0);
  const inOmp = componentLines(components);
  return { components: inOmp, componentsNote: inOmp.length === 0 ? "" : componentsNote(), tiers };
}
