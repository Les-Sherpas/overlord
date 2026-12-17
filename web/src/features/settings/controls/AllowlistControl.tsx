import type { AllowlistSource } from "@overlord/api/settings/allowlist";
import { describedBy } from "@overlord/core/fieldIds";
import { type Chat, useAllowlistChats } from "@overlord/core/settings/allowlist";
import type { ControlProps } from "@overlord/core/settings/control";
import { useId } from "react";
import {
  Combobox,
  ComboboxChip,
  ComboboxChips,
  ComboboxChipsInput,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxItem,
  ComboboxList,
  useComboboxAnchor,
} from "@/components/ui/combobox";
import { controlsText } from "./controls.i18n";

/**
 * An allowlist: its chats as chips, each with its ✕; typing searches the source's other chats, read by overlordd
 * for the user's session alone (`GET /api/settings/allowlists/{source}`), and a pick adds one. A query no chat matches
 * is added as typed. Each change is one write, `+<id> <label>` or `-<id>`, as `config set` takes it; the list is read
 * again once it lands.
 */
export function AllowlistControl({
  row,
  source,
  write,
  disabled,
  landed,
  describedBy: rowIds,
}: ControlProps & { readonly source: AllowlistSource }) {
  const anchor = useComboboxAnchor();
  const hintId = useId();
  const { change, hint, items, loading, pending, query, selected, setQuery, words } =
    useAllowlistChats({ landed, source, write });
  return (
    <div className="flex flex-col gap-1">
      {/* A pick against chips being read again would be diffed against a stale list: none is taken meanwhile. */}
      <Combobox
        disabled={disabled || loading}
        filter={(c: Chat, q: string) => {
          const needle = q.trim().toLowerCase();
          return (
            c.typed === true ||
            c.label.toLowerCase().includes(needle) ||
            c.id.toLowerCase().includes(needle)
          );
        }}
        inputValue={query}
        isItemEqualToValue={(a: Chat, b: Chat) => a.id === b.id}
        itemToStringLabel={(c: Chat) => c.label}
        itemToStringValue={(c: Chat) => c.id}
        items={items}
        multiple
        onInputValueChange={setQuery}
        onValueChange={change}
        value={selected}
      >
        <ComboboxChips className="w-full" ref={anchor}>
          {selected.map((c) => (
            <ComboboxChip
              key={c.id}
              removeLabel={controlsText("removeNamed", { name: c.label })}
              title={c.id}
            >
              <span className="max-w-48 truncate">{c.label}</span>
            </ComboboxChip>
          ))}
          <ComboboxChipsInput
            aria-describedby={describedBy(hint !== null && hintId, rowIds)}
            aria-label={row.label}
            placeholder={
              selected.length === 0
                ? controlsText("addSome", { many: words.what })
                : controlsText("addEllipsis")
            }
          />
        </ComboboxChips>
        <ComboboxContent anchor={anchor}>
          <ComboboxEmpty>
            {pending
              ? controlsText("readingThe", { many: words.what })
              : controlsText("noOther", { many: words.what })}
          </ComboboxEmpty>
          <ComboboxList aria-label={row.label}>
            {(c: Chat) => (
              <ComboboxItem key={c.typed === true ? `+${c.id}` : c.id} value={c}>
                <ChatOption chat={c} query={query} />
              </ComboboxItem>
            )}
          </ComboboxList>
        </ComboboxContent>
      </Combobox>
      {hint === null ? null : (
        <span className="text-muted-foreground text-xs" id={hintId}>
          {hint}
        </span>
      )}
    </div>
  );
}

/** An option: the typed entry as `Add "…"`, a listed chat by its name with its id under it when they differ. */
function ChatOption({ chat, query }: { readonly chat: Chat; readonly query: string }) {
  if (chat.typed === true) {
    return <span>{controlsText("addTyped", { name: query.trim() })}</span>;
  }
  return (
    <span className="flex min-w-0 flex-col">
      <span className="truncate">{chat.label}</span>
      {chat.label === chat.id ? null : (
        <span className="truncate font-mono text-2xs text-muted-foreground">{chat.id}</span>
      )}
    </span>
  );
}
