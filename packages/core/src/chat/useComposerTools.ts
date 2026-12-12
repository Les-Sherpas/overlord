import { useSessionThinking } from "@overlord/api/chat/writes";
import { type ThinkingLevel, useThinkingLevel } from "./thinking";

type ComposerTools = {
  readonly thinking: ThinkingLevel;
  /** The live model's name or ref, when the session reports one. */
  readonly modelName: string | null;
};

/**
 * What the composer's model and thinking chips show: the thinking level and its choices, and the live model's name.
 * `live` false (the session cannot take messages) leaves them unread.
 */
export function useComposerTools(session: string, project: string, live: boolean): ComposerTools {
  const thinking = useThinkingLevel(session, project, live);
  const liveModel = useSessionThinking(session, project, live).data?.model ?? null;
  return {
    modelName: liveModel?.name ?? liveModel?.ref ?? null,
    thinking,
  };
}
