/**
 * Which change-stream topics of overlordd make a plugin screen's live topics stale (README section 6), and what the host
 * relays to a frame. Which grants open a topic is `@overlord/plugin-sdk/grants`. Pure: a stream's topic names and the
 * plugin's id arrive as arguments.
 */
import type { PluginTopic } from "@overlord/api/client/types.gen";

/** The plugin topic a change-stream topic stands for, for plugin `pluginId`; null when no screen follows it. */
export function pluginTopicOf(streamTopic: string, pluginId: string): PluginTopic | null {
  const colon = streamTopic.indexOf(":");
  if (colon === -1) {
    switch (streamTopic) {
      case "snapshot":
      case "sessions":
      case "todos":
      case "artifacts":
        return streamTopic;
      default:
        return null;
    }
  }
  const name = streamTopic.slice(colon + 1);
  switch (streamTopic.slice(0, colon)) {
    case "status":
      return "session-status";
    case "plugin":
      return name === pluginId ? "plugin" : null;
    case "plugin-files":
      return name === pluginId ? "plugin-files" : null;
    default:
      return null;
  }
}

/** What the host relays to a frame after one `changed` event: its subscribed topics that moved, once each, in order. */
export function relayedTopics(
  streamTopics: readonly string[],
  pluginId: string,
  subscribed: ReadonlySet<PluginTopic>,
): PluginTopic[] {
  const moved = new Set<PluginTopic>();
  for (const streamTopic of streamTopics) {
    const topic = pluginTopicOf(streamTopic, pluginId);
    if (topic !== null && subscribed.has(topic)) {
      moved.add(topic);
    }
  }
  return [...moved];
}
