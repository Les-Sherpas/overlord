import { useSessionLastRequest, useSessionThinking } from "@overlord/api/chat/writes";
import { type ChipServed, chipServed, isAutoModel } from "./served";
import { type ThinkingLevel, useThinkingLevel } from "./thinking";

type ComposerTools = {
  readonly thinking: ThinkingLevel;
  /** The live model's name or ref, when the session reports one. */
  readonly modelName: string | null;
  /** Whose choice the chip shows, and with a `mimic/auto*` model what served the last request. */
  readonly served: ChipServed;
};

/**
 * What the composer's model and thinking chips show: the thinking level and its choices, the live model's name, and
 * with a `mimic/auto*` model the model, effort and provider Mimic served the last request with (read only then).
 * `live` false (the session cannot take messages) leaves them unread.
 */
export function useComposerTools(session: string, project: string, live: boolean): ComposerTools {
  const thinking = useThinkingLevel(session, project, live);
  const liveModel = useSessionThinking(session, project, live).data?.model ?? null;
  const ref = liveModel?.ref ?? null;
  const last = useSessionLastRequest(session, project, live && isAutoModel(ref)).data ?? null;
  return {
    modelName: liveModel?.name ?? ref,
    served: chipServed(ref, last),
    thinking,
  };
}
