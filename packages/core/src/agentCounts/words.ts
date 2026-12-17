import type { AgentCounts } from "@overlord/api/client/types.gen";
import { agentCountsText } from "./words.i18n";

/** One count as the strip draws it: its figure (`?` when unknown) and its noun, singular for one. */
export type AgentCountPart = { readonly figure: string; readonly noun: string };

/** How the strip says the counts: three parts, the same three as one line, and the tooltip's lines, one per count. */
export type AgentCountWords = {
  readonly parts: readonly [AgentCountPart, AgentCountPart, AgentCountPart];
  readonly line: string;
  readonly details: readonly [string, string, string];
};

function part(count: number | null, noun: "session" | "agent" | "subagent"): AgentCountPart {
  return {
    figure: count === null ? "?" : String(count),
    noun: agentCountsText(noun, { n: count ?? 2 }),
  };
}

/**
 * The words for every workspace's `counts`: `3 sessions · 2 agents · 4 subagents`, the subagents `?` while omp's agent
 * mesh cannot say, and a tooltip line spelling out what each count holds.
 */
export function agentCountWords({ sessions, agents, subagents }: AgentCounts): AgentCountWords {
  const parts = [
    part(sessions, "session"),
    part(agents, "agent"),
    part(subagents, "subagent"),
  ] as const;
  const said = parts.map((p) => `${p.figure} ${p.noun}`);
  const counted = (i: 0 | 1 | 2) => said[i] ?? "";
  return {
    details: [
      agentCountsText("sessionsDetail", { counted: counted(0) }),
      agentCountsText("agentsDetail", { counted: counted(1) }),
      subagents === null
        ? agentCountsText("subagentsUnknown")
        : agentCountsText("subagentsDetail", { counted: counted(2) }),
    ],
    line: said.join(" · "),
    parts,
  };
}
