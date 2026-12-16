import type { SourceIcon } from "./client/types.gen";

/**
 * The scout sources whose todos are inbound messages, checked against the server's own list (`SourceIcon["source"]`):
 * the Messages page's Needs reply filter and a row's reply state read them.
 */
export const MESSAGE_SOURCES = [
  "slack",
  "gmail-work",
  "gmail-perso",
  "whatsapp",
  "imessage",
] as const satisfies readonly SourceIcon["source"][];

/** Whether a todo's source is one of the messaging scouts'. */
export function isMessageSource(source: string): boolean {
  return MESSAGE_SOURCES.some((s) => s === source);
}
