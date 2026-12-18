import { describedBy } from "@overlord/core/fieldIds";
import {
  type Access,
  type AccessKind,
  type AccessMode,
  accessOptions,
  accessWords,
  formatAccess,
  parseAccess,
} from "@overlord/core/settings/access";
import { useAccessCatalog } from "@overlord/core/settings/accessCatalog";
import { type ControlProps, useField } from "@overlord/core/settings/control";
import { useId } from "react";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";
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
} from "@/components/organisms/Combobox";

type Choice = { readonly name: string; readonly typed?: true };

const MODES: readonly { readonly value: AccessMode; readonly label: (many: string) => string }[] = [
  { label: (many) => `Every ${many === "servers" ? "server" : "skill"}`, value: "all" },
  { label: () => "Only the ones I pick", value: "only" },
  { label: () => "Every one but the ones I pick", value: "except" },
];

/**
 * The MCP servers or skills a role starts with: a mode (everything, only some, everything but some) and, for the
 * last two, the names as chips. Typing searches what is installed, a pick adds it, a name nothing installed answers to
 * (a glob such as `git-*`) is added as typed. Each change is one write of the setting's comma list; a mode with no
 * name yet writes nothing, since an empty list means no filter.
 */
export function AccessControl({
  row,
  kind,
  project,
  write,
  disabled,
  landed,
  describedBy: rowIds,
}: ControlProps & { readonly kind: AccessKind; readonly project: string }) {
  const words = accessWords(kind);
  const anchor = useComboboxAnchor();
  const hintId = useId();
  const catalog = useAccessCatalog(project, kind);
  const stored = row.value ?? "";
  const [access, setAccess] = useField<Access>(stored, landed, parseAccess(stored));
  const [query, setQuery] = useField("", landed, "");
  const options = accessOptions(catalog.names ?? [], access.names);
  const items: Choice[] = options.map((name) => ({ name }));
  const typed = query.trim();
  if (typed !== "" && !options.includes(typed)) {
    items.push({ name: typed, typed: true });
  }
  const change = (next: Access) => {
    setAccess(next);
    const text = formatAccess(next);
    if (text !== stored && (next.mode === "all" || next.names.length > 0)) {
      write(text);
    }
  };
  const hint =
    access.mode !== "all" && access.names.length === 0
      ? `Pick at least one ${words.one}: until then every ${words.one} is allowed.`
      : catalog.error === null
        ? null
        : `The installed ${words.many} could not be read: ${catalog.error}`;
  return (
    <div className="flex flex-col gap-2">
      <Select
        disabled={disabled}
        items={MODES.map((m) => ({ label: m.label(words.many), value: m.value }))}
        onValueChange={(mode: AccessMode | null) => {
          if (mode !== null && mode !== access.mode) {
            change({ mode, names: mode === "all" ? [] : access.names });
          }
        }}
        value={access.mode}
      >
        <SelectTrigger
          aria-describedby={rowIds}
          aria-label={`${row.label}: which`}
          className="w-full"
        >
          <SelectValue className="min-w-0">
            {(value: AccessMode | null) => (
              <span className="truncate">
                {MODES.find((m) => m.value === value)?.label(words.many)}
              </span>
            )}
          </SelectValue>
        </SelectTrigger>
        <SelectContent>
          {MODES.map((m) => (
            <SelectItem key={m.value} value={m.value}>
              {m.label(words.many)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      {access.mode === "all" ? null : (
        <Combobox
          disabled={disabled}
          filter={(c: Choice, q: string) =>
            c.typed === true || c.name.toLowerCase().includes(q.trim().toLowerCase())
          }
          inputValue={query}
          isItemEqualToValue={(a: Choice, b: Choice) => a.name === b.name}
          itemToStringLabel={(c: Choice) => c.name}
          itemToStringValue={(c: Choice) => c.name}
          items={items}
          multiple
          onInputValueChange={setQuery}
          onValueChange={(next: Choice[]) =>
            change({ mode: access.mode, names: next.map((c) => c.name) })
          }
          value={access.names.map((name) => ({ name }))}
        >
          <ComboboxChips className="w-full" ref={anchor}>
            {access.names.map((name) => (
              <ComboboxChip key={name} removeLabel={`Remove ${name}`}>
                <span className="max-w-48 truncate">{name}</span>
              </ComboboxChip>
            ))}
            <ComboboxChipsInput
              aria-describedby={describedBy(hint !== null && hintId, rowIds)}
              aria-label={`${row.label}: ${access.mode === "only" ? "allowed" : "kept out"}`}
              placeholder={access.names.length === 0 ? `Add a ${words.one}…` : "Add…"}
            />
          </ComboboxChips>
          <ComboboxContent anchor={anchor}>
            <ComboboxEmpty>
              {catalog.names === undefined
                ? `Reading the ${words.many}…`
                : `No other ${words.many}.`}
            </ComboboxEmpty>
            <ComboboxList aria-label={row.label}>
              {(c: Choice) => (
                <ComboboxItem key={`${c.typed === true ? "typed:" : ""}${c.name}`} value={c}>
                  {c.typed === true ? <span>Add “{c.name}”</span> : <span>{c.name}</span>}
                </ComboboxItem>
              )}
            </ComboboxList>
          </ComboboxContent>
        </Combobox>
      )}
      {hint === null ? null : (
        <span className="text-muted-foreground text-xs" id={hintId}>
          {hint}
        </span>
      )}
    </div>
  );
}
