import { useSessionThinking, useSetThinking } from "@overlord/api/chat/writes";
import { zThinkingBody } from "@overlord/api/client/zod.gen";
import { messageOf } from "@overlord/api/errors";
import { chatText } from "./chat.i18n";

/** The agent's levels as the owner reads them; any other level shows as the agent names it. */
export function levelWord(level: string): string {
  const key = {
    auto: "thinkingAuto",
    high: "thinkingHigh",
    low: "thinkingLow",
    medium: "thinkingMedium",
    minimal: "thinkingMinimal",
    off: "thinkingOff",
    xhigh: "thinkingXhigh",
  }[level];
  return key === undefined ? level : chatText(key as "thinkingAuto");
}

/** The session's thinking level, the levels its live model offers, and `POST /thinking` to pick another. */
export type ThinkingLevel = {
  readonly current: string | null;
  readonly levels: readonly string[];
  readonly choose: (level: unknown) => void;
  readonly pending: boolean;
  readonly error: string | null;
};

export function useThinkingLevel(
  session: string,
  project: string,
  enabled: boolean,
): ThinkingLevel {
  const thinking = useSessionThinking(session, project, enabled);
  const set = useSetThinking(session, project);
  return {
    choose: (value) => {
      const level = zThinkingBody.shape.level.safeParse(value).data;
      if (level !== undefined) {
        set.mutate({ body: { level }, path: { id: session }, query: { project } });
      }
    },
    current: thinking.data?.current ?? null,
    error: set.error === null ? null : messageOf(set.error),
    levels: thinking.data?.levels ?? [],
    pending: set.isPending,
  };
}
