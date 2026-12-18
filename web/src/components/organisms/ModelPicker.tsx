import { groupModels, type ModelGroup, modelName } from "@overlord/core/models";
import { useEffect, useMemo, useState } from "react";
import {
  Combobox,
  ComboboxCollection,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxGroup,
  ComboboxInput,
  ComboboxItem,
  ComboboxLabel,
  ComboboxList,
} from "@/components/organisms/Combobox";

/** The choice that picks no model of its own: the value `null` stands for, when `fallback` names it. */
const FALLBACK = "";

/** How the input is named and described: a field's attributes, or a label elsewhere by id. */
type InputAttrs = {
  readonly id?: string;
  readonly "aria-describedby"?: string | undefined;
  readonly "aria-invalid"?: boolean;
  readonly "aria-required"?: true | undefined;
  readonly "aria-labelledby"?: string;
  readonly "aria-label"?: string;
};

/** With a `fallback`, `null` is a choice of its own, picked like a model; without one, every pick is a model. */
type FallbackChoice =
  | { readonly fallback: string; readonly onPick: (model: string | null) => void }
  | { readonly fallback?: undefined; readonly onPick: (model: string) => void };

/**
 * The listed models to search and pick from, grouped by provider, each read by its name with its id under it; a
 * search matches either. A stored id the list does not hold leads it, so it still reads. `fallback` is the first
 * choice's words when the value may be no model of its own (`null`: "Default model (…)", "Same as the main
 * session"). Clearing the field (a second Escape) is not a pick: the last choice stays.
 */
export function ModelPicker({
  attrs,
  listed,
  pending = false,
  value,
  disabled = false,
  className,
  ...choice
}: {
  readonly attrs: InputAttrs;
  readonly listed: readonly string[] | undefined;
  readonly pending?: boolean;
  readonly value: string | null;
  readonly disabled?: boolean;
  readonly className?: string;
} & FallbackChoice) {
  const { fallback } = choice;
  const groups = useMemo(() => {
    const models = listed ?? [];
    const grouped = groupModels(
      value === null || models.includes(value) ? models : [value, ...models],
    );
    return fallback === undefined ? grouped : [{ items: [FALLBACK], label: "" }, ...grouped];
  }, [listed, value, fallback]);
  const label = (m: string) => (m === FALLBACK ? (fallback ?? "") : modelName(m));
  const chosen = value ?? (fallback === undefined ? null : FALLBACK);
  // Base UI empties the field on a second Escape; a remount shows the kept choice again, focused.
  const [cleared, setCleared] = useState(0);
  useEffect(() => {
    if (cleared > 0 && attrs.id !== undefined) {
      document.getElementById(attrs.id)?.focus();
    }
  }, [cleared, attrs.id]);
  return (
    <Combobox
      disabled={disabled}
      // Opened on the chosen model's name, the list shows every model: the name is no query.
      filter={(m: string, query: string) => {
        const q = query.trim().toLowerCase();
        return (
          (chosen !== null && query === label(chosen)) ||
          label(m).toLowerCase().includes(q) ||
          m.toLowerCase().includes(q)
        );
      }}
      items={groups}
      itemToStringLabel={label}
      key={cleared}
      onValueChange={(v: string | null) => {
        if (v === null) {
          setCleared((n) => n + 1);
        } else if (choice.fallback === undefined) {
          choice.onPick(v);
        } else {
          choice.onPick(v === FALLBACK ? null : v);
        }
      }}
      openOnInputClick={true}
      value={chosen}
    >
      <ComboboxInput
        {...attrs}
        autoCapitalize="none"
        autoCorrect="off"
        className={
          className ?? "w-full pointer-coarse:[&_[data-slot=input-group-addon]_button]:w-11"
        }
        disabled={disabled}
        placeholder={pending ? "Reading the models…" : "Search the models"}
        spellCheck={false}
      />
      <ComboboxContent>
        <ComboboxEmpty>{pending ? "Reading the models…" : "No model matches."}</ComboboxEmpty>
        <ComboboxList>
          {(group: ModelGroup) => (
            <ComboboxGroup items={[...group.items]} key={group.label === "" ? "_" : group.label}>
              {group.label === "" ? null : <ComboboxLabel>{group.label}</ComboboxLabel>}
              <ComboboxCollection>
                {(m: string) => (
                  <ComboboxItem key={m} value={m}>
                    {m === FALLBACK ? (
                      fallback
                    ) : (
                      <span className="flex min-w-0 flex-col">
                        <span>{modelName(m)}</span>
                        <span className="font-mono text-muted-foreground text-xs [overflow-wrap:anywhere]">
                          {m}
                        </span>
                      </span>
                    )}
                  </ComboboxItem>
                )}
              </ComboboxCollection>
            </ComboboxGroup>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  );
}
