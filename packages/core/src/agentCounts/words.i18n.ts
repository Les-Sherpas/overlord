import { messages } from "../i18n/messages";

export const agentCountsText = messages({
  en: {
    agent: "{n:agent|agents}",
    agentsDetail: "{counted} running: one omp per live session",
    session: "{n:session|sessions}",
    sessionsDetail: "{counted} in every workspace: main, workers, reviewers, orchestrators",
    subagent: "{n:subagent|subagents}",
    subagentsDetail: "{counted} running: the task children of those agents",
    subagentsUnknown: "Subagents unknown: omp's agent mesh does not answer",
  },
  fr: {
    agent: "{n:agent|agents}",
    agentsDetail: "{counted} en cours\u00a0: un omp par session active",
    session: "{n:session|sessions}",
    sessionsDetail:
      "{counted} dans tous les espaces\u00a0: principale, workers, relecteurs, orchestrateurs",
    subagent: "{n:sous-agent|sous-agents}",
    subagentsDetail: "{counted} en cours\u00a0: les enfants de tâche de ces agents",
    subagentsUnknown: "Sous-agents inconnus\u00a0: le maillage d'agents d'omp ne répond pas",
  },
});
