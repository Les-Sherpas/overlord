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
} from "@/components/ui/combobox";
import type { ControlAttrs } from "./Field";
import { setupPageText } from "./setup.i18n";

/**
 * The listed models to search and pick from, grouped by provider, each read by its name with its id under it; a
 * search matches either. Clearing the field (a second Escape) is not a pick: the last model chosen stays, so the form
 * and the URL's draft never disagree.
 */
export function ModelPicker({
  attrs,
  listed,
  pending,
  value,
  onPick,
}: {
  readonly attrs: ControlAttrs;
  readonly listed: readonly string[] | undefined;
  readonly pending: boolean;
  readonly value: string;
  readonly onPick: (model: string) => void;
}) {
  const groups = useMemo(() => groupModels(listed ?? []), [listed]);
  // Base UI empties the field on a second Escape; a remount shows the kept model again, focused.
  const [cleared, setCleared] = useState(0);
  useEffect(() => {
    if (cleared > 0) {
      document.getElementById(attrs.id)?.focus();
    }
  }, [cleared, attrs.id]);
  return (
    <Combobox
      filter={(m: string, query: string) => {
        const q = query.trim().toLowerCase();
        return modelName(m).toLowerCase().includes(q) || m.toLowerCase().includes(q);
      }}
      items={groups}
      itemToStringLabel={modelName}
      key={cleared}
      onValueChange={(v: string | null) => {
        if (v === null) {
          setCleared((n) => n + 1);
        } else {
          onPick(v);
        }
      }}
      value={value === "" ? null : value}
    >
      <ComboboxInput
        {...attrs}
        autoCapitalize="none"
        autoCorrect="off"
        className="w-full pointer-coarse:[&_[data-slot=input-group-addon]_button]:w-11"
        placeholder={setupPageText(pending ? "readingModels" : "searchModels")}
        spellCheck={false}
      />
      <ComboboxContent>
        <ComboboxEmpty>{setupPageText(pending ? "readingModels" : "noModelMatches")}</ComboboxEmpty>
        <ComboboxList>
          {(group: ModelGroup) => (
            <ComboboxGroup items={[...group.items]} key={group.label}>
              <ComboboxLabel>{group.label}</ComboboxLabel>
              <ComboboxCollection>
                {(m: string) => (
                  <ComboboxItem key={m} value={m}>
                    <span className="flex min-w-0 flex-col">
                      <span>{modelName(m)}</span>
                      <span className="font-mono text-muted-foreground text-xs [overflow-wrap:anywhere]">
                        {m}
                      </span>
                    </span>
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
