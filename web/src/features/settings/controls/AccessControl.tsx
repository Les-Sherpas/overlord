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
import { capitalise } from "@overlord/core/text";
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
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { controlsText } from "./controls.i18n";

type Choice = { readonly name: string; readonly typed?: true };

const MODES: readonly AccessMode[] = ["all", "only", "except"];

/** A mode's label: `all` says every entry of the kind. */
function modeLabel(mode: AccessMode, every: string): string {
  switch (mode) {
    case "all":
      return capitalise(every);
    case "only":
      return controlsText("onlyPicked");
    case "except":
      return controlsText("allButPicked");
  }
}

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
      ? controlsText("pickAtLeast", { every: words.every, one: words.one })
      : catalog.error === null
        ? null
        : controlsText("installedUnread", { error: catalog.error, many: words.many });
  return (
    <div className="flex flex-col gap-2">
      <Select
        disabled={disabled}
        items={MODES.map((m) => ({ label: modeLabel(m, words.every), value: m }))}
        onValueChange={(mode: AccessMode | null) => {
          if (mode !== null && mode !== access.mode) {
            change({ mode, names: mode === "all" ? [] : access.names });
          }
        }}
        value={access.mode}
      >
        <SelectTrigger
          aria-describedby={rowIds}
          aria-label={controlsText("which", { name: row.label })}
          className="w-full"
        >
          <SelectValue className="min-w-0">
            {(value: AccessMode | null) => (
              <span className="truncate">
                {value === null ? null : modeLabel(value, words.every)}
              </span>
            )}
          </SelectValue>
        </SelectTrigger>
        <SelectContent>
          {MODES.map((m) => (
            <SelectItem key={m} value={m}>
              {modeLabel(m, words.every)}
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
              <ComboboxChip key={name} removeLabel={controlsText("removeNamed", { name })}>
                <span className="max-w-48 truncate">{name}</span>
              </ComboboxChip>
            ))}
            <ComboboxChipsInput
              aria-describedby={describedBy(hint !== null && hintId, rowIds)}
              aria-label={controlsText(access.mode === "only" ? "namedAllowed" : "namedKeptOut", {
                name: row.label,
              })}
              placeholder={
                access.names.length === 0
                  ? controlsText("addOneOf", { a: words.a })
                  : controlsText("addEllipsis")
              }
            />
          </ComboboxChips>
          <ComboboxContent anchor={anchor}>
            <ComboboxEmpty>
              {catalog.names === undefined
                ? controlsText("readingThe", { many: words.many })
                : controlsText("noOther", { many: words.many })}
            </ComboboxEmpty>
            <ComboboxList aria-label={row.label}>
              {(c: Choice) => (
                <ComboboxItem key={c.typed === true ? `+${c.name}` : c.name} value={c}>
                  {c.typed === true ? (
                    <span>{controlsText("addTyped", { name: c.name })}</span>
                  ) : (
                    <span>{c.name}</span>
                  )}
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
