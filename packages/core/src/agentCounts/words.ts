import type { AgentCounts } from "@overlord/api/client/types.gen";

/** One count as the strip draws it: its figure (`?` when unknown) and its noun, singular for one. */
export type AgentCountPart = { readonly figure: string; readonly noun: string };

/** How the strip says the counts: three parts, the same three as one line, and the tooltip's lines, one per count. */
export type AgentCountWords = {
  readonly parts: readonly [AgentCountPart, AgentCountPart, AgentCountPart];
  readonly line: string;
  readonly details: readonly [string, string, string];
};

function part(count: number | null, one: string): AgentCountPart {
  return { figure: count === null ? "?" : String(count), noun: count === 1 ? one : `${one}s` };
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
  return {
    details: [
      `${said[0]} in every workspace: main, workers, reviewers, orchestrators`,
      `${said[1]} running: one omp per live session`,
      subagents === null
        ? "Subagents unknown: omp's agent mesh does not answer"
        : `${said[2]} running: the task children of those agents`,
    ],
    line: said.join(" · "),
    parts,
  };
}
