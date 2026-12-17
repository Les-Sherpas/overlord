import { sourcesText } from "./sources.i18n";

/** A channel todos come from, as people read it. */
export type SourceName = {
  readonly key: Parameters<typeof sourcesText>[0];
  /** The corner letter telling apart two sources of one service. */
  readonly badge?: string;
};

/** Each channel a todo comes from, as the server names its scouts (`scout/settings.rs::source_name`). */
export const SOURCE_NAMES: Readonly<Record<string, SourceName>> = {
  "gmail-perso": { badge: "P", key: "gmailPersonal" },
  "gmail-work": { badge: "W", key: "gmailWork" },
  imessage: { key: "imessage" },
  panel: { key: "panel" },
  slack: { key: "slack" },
  whatsapp: { key: "whatsapp" },
};

/** A channel's name for people: its label, or the channel as written for one this build does not know. */
export function sourceLabel(channel: string): string {
  const name = SOURCE_NAMES[channel];
  return name === undefined ? channel : sourcesText(name.key);
}
