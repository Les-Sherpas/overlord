import { usePersistedFlag } from "@/lib/storage";

/** Whether the chat draws every run of thinking and tool calls open, remembered per browser; off, they fold. */
export function useChatDetails(): readonly [boolean, (on: boolean) => void] {
  return usePersistedFlag("chat.details");
}
