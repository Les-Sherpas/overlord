import type { SourceIcon } from "@overlord/api/client/types.gen";

const SCOUT_SOURCES: readonly string[] = [
  "slack",
  "gmail-work",
  "gmail-perso",
  "whatsapp",
  "imessage",
] satisfies SourceIcon["source"][];

/** Whether a row's channel is a scout's source, which takes an uploaded icon. */
export function isScoutSource(channel: string | undefined): channel is SourceIcon["source"] {
  return channel !== undefined && SCOUT_SOURCES.includes(channel);
}
