import {
  groupModels,
  levelOf,
  type ModelEfforts,
  type ModelGroup,
  modelName,
  modelSelection,
  splitModelSelection,
} from "@overlord/core/models";
import { type ReactNode, useEffect, useId, useMemo, useState } from "react";
import { Button } from "@/components/atoms/Button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";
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

const FALLBACK = "";
// Neither a configured effort nor part of a selector.
const NO_OVERRIDE = "\n";
const NO_LEVELS: readonly string[] = [];

export function ModelOptionText({
  label,
  id,
  children,
}: {
  readonly label: string;
  readonly id: string;
  readonly children?: ReactNode;
}) {
  return (
    <span className="flex min-w-0 flex-col [overflow-wrap:anywhere]">
      <span>{label}</span> <span className="font-mono text-muted-foreground text-xs">{id}</span>
      {children === undefined ? null : <> {children}</>}
    </span>
  );
}

/** The unmodified OMP ladder. An unset override is not an effort level. */
export function EffortPicker({
  levels,
  value,
  disabled = false,
  onPick,
  unsetLabel,
  pending = false,
  conflicting,
}: {
  readonly levels: readonly string[] | undefined;
  readonly value: string | null;
  readonly disabled?: boolean;
  readonly onPick: (effort: string | null) => void;
  readonly unsetLabel?: string | undefined;
  readonly pending?: boolean;
  readonly conflicting?: readonly string[] | undefined;
}) {
  const id = useId();
  const valid =
    value === null || (levels?.includes(value) === true && !conflicting?.includes(value));
  const items = (levels ?? []).map((level) => ({ label: level, value: level }));
  if (levels?.length && unsetLabel !== undefined) {
    items.push({ label: unsetLabel, value: NO_OVERRIDE });
  }
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
      <span className="text-sm" id={id}>
        Effort
      </span>
      {levels?.length ? (
        <Select
          items={items}
          value={valid ? (value ?? (unsetLabel === undefined ? null : NO_OVERRIDE)) : null}
          onValueChange={(next, details) => {
            // Base UI also reports a removed option via onValueChange, resetting it
            // to the initial value. Only a pointer or keyboard item press is a write.
            if (details.reason !== "item-press") {
              details.cancel();
              return;
            }
            if (next === NO_OVERRIDE && unsetLabel !== undefined) {
              onPick(null);
            } else if (
              typeof next === "string" &&
              levels.includes(next) &&
              !conflicting?.includes(next)
            ) {
              onPick(next);
            }
          }}
        >
          <SelectTrigger aria-labelledby={id} className="min-w-0 max-w-full" disabled={disabled}>
            <SelectValue placeholder="Choose effort" />
          </SelectTrigger>
          <SelectContent align="start">
            {items.map((item) => (
              <SelectItem
                disabled={conflicting?.includes(item.value) === true}
                key={item.value}
                value={item.value}
              >
                {item.label}
                {conflicting?.includes(item.value) ? " (conflicts with a model ID)" : ""}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      ) : (
        <span className="text-sm text-muted-foreground" aria-live="polite">
          {pending
            ? "Loading effort…"
            : levels === undefined
              ? "Unavailable"
              : "Not supported by this model"}
        </span>
      )}
      {valid || pending ? null : (
        <span className="basis-full text-sm text-muted-foreground" role="status">
          Effort “{value}” is unavailable for this model.
        </span>
      )}
    </div>
  );
}

type InputAttrs = {
  readonly id?: string;
  readonly "aria-describedby"?: string | undefined;
  readonly "aria-invalid"?: boolean | undefined;
  readonly "aria-required"?: true | undefined;
  readonly "aria-labelledby"?: string;
  readonly "aria-label"?: string;
};

type Choice =
  | {
      readonly fallback?: string;
      readonly explicitEffort: string | null;
      /** A role can override effort without overriding its inherited model. */
      readonly inherited?: { readonly model: string | null };
      readonly onPickPair: (model: string | null, effort: string | null) => void;
    }
  | {
      readonly fallback?: string;
      readonly onPick: (model: string | null) => void;
      readonly explicitEffort?: undefined;
      readonly inherited?: undefined;
      readonly onPickPair?: undefined;
    }
  | {
      readonly fallback?: undefined;
      readonly onPick: (model: string) => void;
      readonly explicitEffort?: undefined;
      readonly inherited?: undefined;
      readonly onPickPair?: undefined;
    };

/** Search is transient. A change to a model which cannot keep a saved effort waits for an explicit new choice. */
export function ModelPicker({
  attrs,
  listed,
  efforts,
  pending = false,
  value,
  disabled = false,
  className,
  effortUnsetLabel = "No override",
  off,
  unforced,
  onDraftChange,
  storesSelector = false,
  ...choice
}: {
  readonly attrs: InputAttrs;
  readonly listed: readonly string[] | undefined;
  readonly efforts?: ModelEfforts | undefined;
  readonly pending?: boolean;
  readonly value: string | null;
  readonly disabled?: boolean;
  readonly className?: string;
  readonly effortUnsetLabel?: string;
  readonly off?: string | undefined;
  readonly unforced?: readonly string[] | undefined;
  readonly onDraftChange?: (pending: boolean) => void;
  /** Settings that persist an encoded selector must refuse any pair ambiguous in that encoding. */
  readonly storesSelector?: boolean;
} & Choice) {
  const { fallback, inherited, explicitEffort } = choice;
  const separate = choice.onPickPair !== undefined;
  const encoded = !separate || storesSelector;
  const offLabel = "Off: never fall back";
  const id = useId();
  const fieldId = attrs.id ?? id;
  const saved =
    explicitEffort !== undefined
      ? { model: value, effort: explicitEffort }
      : value === null
        ? { model: null, effort: null }
        : splitModelSelection(value, listed);
  const [draft, setDraft] = useState<{ model: string | null }>();
  const changing = draft !== undefined;
  useEffect(() => onDraftChange?.(changing), [changing, onDraftChange]);
  const model = changing ? draft.model : saved.model;
  const effort = saved.effort;
  const effective = model ?? inherited?.model;
  const levels =
    effective !== off && effective !== undefined && effective !== null && efforts !== undefined
      ? (efforts[effective] ?? NO_LEVELS)
      : undefined;
  const conflicting =
    !encoded || effective === undefined || effective === null
      ? undefined
      : levels?.filter((level) => listed?.includes(modelSelection(effective, level)) === true);
  const known = model !== null && (model === off || listed?.includes(model) === true);
  const chosen = model ?? (fallback === undefined ? null : FALLBACK);
  const groups = useMemo(() => {
    const grouped = groupModels(listed ?? []);
    const special = [
      ...(fallback === undefined ? [] : [FALLBACK]),
      ...(off === undefined ? [] : [off]),
    ];
    return special.length === 0 ? grouped : [{ items: special, label: "" }, ...grouped];
  }, [listed, fallback, off]);
  const label = (m: string) =>
    m === FALLBACK ? (fallback ?? "") : m === off ? offLabel : modelName(m) + levelOf(m);
  // Base UI empties the field on a second Escape. Keep the saved choice, not search text.
  const [cleared, setCleared] = useState(0);
  useEffect(() => {
    if (cleared > 0) {
      document.getElementById(fieldId)?.focus();
    }
  }, [cleared, fieldId]);

  const available = (next: string | null, level: string) => {
    const key = next ?? inherited?.model;
    return (
      key !== undefined &&
      key !== null &&
      key !== off &&
      listed?.includes(key) === true &&
      efforts?.[key]?.includes(level) === true &&
      (!encoded || !listed.includes(modelSelection(key, level)))
    );
  };
  const pick = (next: string | null, level: string | null) => {
    if (disabled || (level !== null && !available(next, level))) {
      return;
    }
    if (choice.onPickPair !== undefined) {
      if (
        (next === null || next === off || listed?.includes(next) === true) &&
        (next !== value || level !== effort)
      ) {
        choice.onPickPair(next, level);
      }
    } else if (next === null) {
      if (choice.fallback !== undefined && value !== null) {
        choice.onPick(null);
      }
    } else if (next === off || listed?.includes(next) === true) {
      const selector = modelSelection(next, level);
      if (selector !== value || level !== effort) {
        choice.onPick(selector);
      }
    }
    setDraft(undefined);
  };
  const pickModel = (next: string | null) => {
    if (next === saved.model) {
      setDraft(undefined);
    } else if (
      effort !== null &&
      next !== off &&
      (next !== null || inherited !== undefined) &&
      !available(next, effort)
    ) {
      setDraft({ model: next });
    } else {
      pick(next, next === off || (next === null && inherited === undefined) ? null : effort);
    }
  };
  const canEditEffort =
    effective !== null &&
    effective !== undefined &&
    effective !== off &&
    listed?.includes(effective) === true;
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <Combobox
        disabled={disabled}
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
        onValueChange={(v: string | null, details) => {
          if (v === null) {
            // Empty search is not a committed clear. Base UI still restores the
            // selection when the popup closes. Only a second Escape needs a reset.
            if (details.reason === "escape-key") {
              setCleared((n) => n + 1);
            } else {
              details.cancel();
            }
          } else {
            pickModel(v === FALLBACK ? null : v);
          }
        }}
        openOnInputClick
        value={chosen}
      >
        <ComboboxInput
          {...attrs}
          id={fieldId}
          autoCapitalize="none"
          autoCorrect="off"
          className={
            className ?? "w-full pointer-coarse:[&_[data-slot=input-group-addon]_button]:w-11"
          }
          disabled={disabled}
          placeholder={pending ? "Reading the models…" : "Search the models"}
          spellCheck={false}
          title={model ?? undefined}
        />
        <ComboboxContent>
          <ComboboxEmpty>{pending ? "Reading the models…" : "No model matches."}</ComboboxEmpty>
          <ComboboxList>
            {(group: ModelGroup) => (
              <ComboboxGroup items={[...group.items]} key={group.items[0]}>
                {group.label === "" ? null : <ComboboxLabel>{group.label}</ComboboxLabel>}
                <ComboboxCollection>
                  {(m: string) => (
                    <ComboboxItem key={m} value={m}>
                      {m === FALLBACK || m === off ? (
                        label(m)
                      ) : (
                        <ModelOptionText id={m} label={label(m)}>
                          {unforced?.includes(m) ? (
                            <span className="text-muted-foreground text-xs">
                              validated after the call
                            </span>
                          ) : null}
                        </ModelOptionText>
                      )}
                    </ComboboxItem>
                  )}
                </ComboboxCollection>
              </ComboboxGroup>
            )}
          </ComboboxList>
        </ComboboxContent>
      </Combobox>
      {model === null || known || listed === undefined ? null : (
        <p className="text-sm text-muted-foreground" role="status">
          {changing ? "Draft" : "Saved"} model “{model}” is no longer listed. Search to replace it.
        </p>
      )}
      <EffortPicker
        conflicting={conflicting}
        disabled={disabled || !canEditEffort}
        levels={canEditEffort ? levels : undefined}
        onPick={(next) => pick(model, next)}
        pending={pending}
        unsetLabel={changing ? undefined : effortUnsetLabel}
        value={effort}
      />
      {!changing &&
      effort !== null &&
      (canEditEffort ? levels?.length === 0 : separate && saved.model === null) ? (
        <Button
          className="self-start"
          disabled={disabled}
          onClick={() => pick(model, null)}
          size="dense"
          type="button"
          variant="outline"
        >
          Clear effort override
        </Button>
      ) : null}
      {changing ? (
        <div className="flex flex-wrap gap-1">
          <Button
            disabled={disabled || (model !== null && !known)}
            onClick={() => pick(model, null)}
            size="dense"
            type="button"
            variant="outline"
          >
            Switch without effort override
          </Button>
          <Button onClick={() => setDraft(undefined)} size="dense" type="button" variant="ghost">
            Cancel model change
          </Button>
        </div>
      ) : null}
    </div>
  );
}
