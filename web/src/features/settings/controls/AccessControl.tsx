import { describedBy } from "@overlord/core/fieldIds";
import {
  type Access,
  type AccessKind,
  type AccessMode,
  accessOptions,
  accessReady,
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
  { label: () => "Only the ones I pick, with exceptions", value: "mixed" },
];

function changeMode(access: Access, mode: AccessMode): Access {
  switch (mode) {
    case "all":
      return { mode, names: [] };
    case "mixed":
      return {
        excluded: access.mode === "except" ? access.names : [],
        mode,
        names: access.mode === "only" ? access.names : [],
      };
    case "only":
      return { mode, names: access.names };
    case "except":
      return { mode, names: access.mode === "mixed" ? access.excluded : access.names };
  }
}

/** Filtered modes write only after their lists are complete; the existing saved access applies meanwhile. */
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
  const hintId = useId();
  const catalog = useAccessCatalog(project, kind);
  const stored = row.value ?? "";
  const [access, setAccess] = useField<Access>(stored, landed, parseAccess(stored));
  const change = (next: Access) => {
    setAccess(next);
    const text = formatAccess(next);
    if (text !== null && text !== stored) {
      write(text);
    }
  };
  const hint = !accessReady(access)
    ? `Pick at least one ${words.one}${access.mode === "mixed" ? " in each list" : ""}. The saved access still applies.`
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
            change(changeMode(access, mode));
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
        <AccessChips
          describedBy={describedBy(hint !== null && hintId, rowIds)}
          disabled={disabled}
          installed={catalog.names}
          label={access.mode === "except" ? "Kept out" : "Allowed"}
          landed={landed}
          names={access.names}
          onChange={(names) => change({ ...access, names })}
          rowLabel={row.label}
          showLabel={access.mode === "mixed"}
          words={words}
        />
      )}
      {access.mode === "mixed" ? (
        <AccessChips
          describedBy={describedBy(hint !== null && hintId, rowIds)}
          disabled={disabled}
          installed={catalog.names}
          label="Kept out"
          landed={landed}
          names={access.excluded}
          onChange={(excluded) => change({ ...access, excluded })}
          rowLabel={row.label}
          showLabel
          words={words}
        />
      ) : null}
      {hint === null ? null : (
        <span className="text-muted-foreground text-xs" id={hintId}>
          {hint}
        </span>
      )}
    </div>
  );
}

function AccessChips({
  describedBy,
  disabled,
  installed,
  label,
  landed,
  names,
  onChange,
  rowLabel,
  showLabel,
  words,
}: Pick<ControlProps, "describedBy" | "disabled" | "landed"> & {
  readonly installed: readonly string[] | undefined;
  readonly label: string;
  readonly names: readonly string[];
  readonly onChange: (names: string[]) => void;
  readonly rowLabel: string;
  readonly showLabel: boolean;
  readonly words: { readonly one: string; readonly many: string };
}) {
  const anchor = useComboboxAnchor();
  const [query, setQuery] = useField("", landed, "");
  const options = accessOptions(installed ?? [], names);
  const items: Choice[] = options.map((name) => ({ name }));
  const typed = query.trim();
  if (typed !== "" && !options.includes(typed)) {
    items.push({ name: typed, typed: true });
  }
  return (
    <div className="flex flex-col gap-1">
      {showLabel ? <span className="text-muted-foreground text-xs">{label}</span> : null}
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
        onValueChange={(next: Choice[]) => onChange(next.map((c) => c.name))}
        value={names.map((name) => ({ name }))}
      >
        <ComboboxChips className="w-full" ref={anchor}>
          {names.map((name) => (
            <ComboboxChip key={name} removeLabel={`Remove ${name}`}>
              <span className="max-w-48 truncate">{name}</span>
            </ComboboxChip>
          ))}
          <ComboboxChipsInput
            aria-describedby={describedBy}
            aria-label={`${rowLabel}: ${label.toLowerCase()}`}
            placeholder={names.length === 0 ? `Add a ${words.one}…` : "Add…"}
          />
        </ComboboxChips>
        <ComboboxContent anchor={anchor}>
          <ComboboxEmpty>
            {installed === undefined ? `Reading the ${words.many}…` : `No other ${words.many}.`}
          </ComboboxEmpty>
          <ComboboxList aria-label={`${rowLabel}: ${label.toLowerCase()}`}>
            {(c: Choice) => (
              <ComboboxItem key={`${c.typed === true ? "typed:" : ""}${c.name}`} value={c}>
                {c.typed === true ? <span>Add “{c.name}”</span> : <span>{c.name}</span>}
              </ComboboxItem>
            )}
          </ComboboxList>
        </ComboboxContent>
      </Combobox>
    </div>
  );
}
