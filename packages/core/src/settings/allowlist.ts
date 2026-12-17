import { messageOf } from "@overlord/api/errors";
import { type AllowlistSource, useAllowlist } from "@overlord/api/settings/allowlist";
import { useState } from "react";
import { allowlistText } from "./allowlist.i18n";

/** A chat (Slack: a channel): the id the scout reads it by, its name, and `typed` for one entered by hand. */
export type Chat = { readonly id: string; readonly label: string; readonly typed?: true };

/** What each source's chats are called, and what typing one by hand takes. */
function allowlistWords(source: AllowlistSource): {
  readonly what: string;
  readonly typed: string;
} {
  return source === "slack"
    ? { typed: allowlistText("channelNameOrId"), what: allowlistText("channels") }
    : { typed: allowlistText("chatId"), what: allowlistText("chats") };
}

/**
 * The entry a typed query adds when no chat is named so: Slack takes one word (a leading `#` dropped); a chat takes
 * its id, then an optional label, the id standing in for a missing one.
 */
function typedChat(source: AllowlistSource, query: string): Chat | null {
  const text = query.trim();
  if (text === "") {
    return null;
  }
  if (source === "slack") {
    const name = text.replace(/^#/u, "");
    return { id: name, label: name, typed: true };
  }
  const [id = "", ...rest] = text.split(/\s+/u);
  return { id, label: rest.join(" ") || id, typed: true };
}

/**
 * The write a change of the chips makes, as `config set` takes it: `+<id> <label>` for a chat added (Slack: `+<id>`,
 * its name is its id), `-<id>` for one dropped; null when `next` holds what `selected` does.
 */
export function allowlistWrite(
  source: AllowlistSource,
  selected: readonly Chat[],
  next: readonly Chat[],
): string | null {
  const added = next.find((c) => !selected.some((s) => s.id === c.id));
  if (added !== undefined) {
    return source === "slack" ? `+${added.id}` : `+${added.id} ${added.label}`;
  }
  const removed = selected.find((s) => !next.some((c) => c.id === s.id));
  return removed === undefined ? null : `-${removed.id}`;
}

/**
 * An allowlist's state: its chats as chips (`selected`), the source's other chats plus the typed entry as the options
 * (`items`), and the reason the list is short when it could not be read (`hint`). A pick against chips being read
 * again would be diffed against a stale list, so `change` takes none meanwhile. Each change is one write, `+<id> <label>`
 * or `-<id>`; the list is read again once it lands.
 */
export function useAllowlistChats({
  source,
  write,
  landed,
}: {
  readonly source: AllowlistSource;
  readonly write: (value: string) => void;
  readonly landed: number;
}) {
  const [query, setQuery] = useState("");
  const chats = useAllowlist(source, landed);
  const selected: readonly Chat[] = chats.data?.selected ?? [];
  const available: readonly Chat[] = chats.data?.available ?? [];
  const typed = typedChat(source, query);
  const named = typed !== null && [...selected, ...available].some((c) => c.id === typed.id);
  const items: readonly Chat[] = typed === null || named ? available : [...available, typed];
  const words = allowlistWords(source);
  let hint: string | null = null;
  if (chats.isError) {
    hint = messageOf(chats.error);
  } else if (chats.data?.error) {
    hint = allowlistText("cantList", { error: chats.data.error, ...words });
  }
  const change = (next: readonly Chat[]) => {
    // The chips are the list as last read: until a landed write's re-read is in, a diff against them would repeat it.
    if (chats.isFetching) {
      return;
    }
    const value = allowlistWrite(source, selected, next);
    if (value === null) {
      return;
    }
    write(value);
    if (value.startsWith("+")) {
      setQuery("");
    }
  };
  return {
    change,
    hint,
    items,
    loading: chats.isFetching,
    pending: chats.isPending,
    query,
    selected,
    setQuery,
    words,
  };
}
