/** A channel todos come from, as people read it. */
export type SourceName = {
  readonly label: string;
  /** The corner letter telling apart two sources of one service. */
  readonly badge?: string;
};

/** Each channel a todo comes from, as the server names its scouts (`scout/settings.rs::source_name`). */
export const SOURCE_NAMES: Readonly<Record<string, SourceName>> = {
  "gmail-perso": { badge: "P", label: "Gmail (personal)" },
  "gmail-work": { badge: "W", label: "Gmail (work)" },
  imessage: { label: "iMessage" },
  panel: { label: "Typed by you" },
  slack: { label: "Slack" },
  whatsapp: { label: "WhatsApp" },
};

/** A channel's name for people: its label, or the channel as written for one this build does not know. */
export function sourceLabel(channel: string): string {
  return SOURCE_NAMES[channel]?.label ?? channel;
}
