import { Autocomplete } from "@base-ui/react/autocomplete";
import { describedBy } from "@overlord/core/fieldIds";
import { type ModelGroup, modelName } from "@overlord/core/models";
import type { ControlProps } from "@overlord/core/settings/control";
import { useModelField } from "@overlord/core/settings/modelField";
import { capitalise } from "@overlord/core/text";
import { ChevronDownIcon } from "lucide-react";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Tip } from "@/components/atoms/Tooltip";
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupInput,
} from "@/components/molecules/InputGroup";

/**
 * A model id: picked from the catalog's models (`GET /api/models`), the row's explicit Off where it has one, or
 * typed in full, a `:level` suffix included. Picking a listed model keeps the current `:level`, as the panel's picker
 * did, and writes it at once, as the other controls do; typed text waits for Enter or Save, and Revert puts back the
 * stored id; an emptied field shows the model it falls back to. A typed id the list does not hold is said before Save,
 * since the row's session restarts on it. On a phone the model's name is a line of its own above the field, in full.
 */
export function ModelControl({
  row,
  write,
  reset,
  disabled,
  error,
  describedBy: rowIds,
}: ControlProps) {
  const field = useModelField({ reset, row, write });
  const { dirty, hint, items, named, off, stored, typed, unforced } = field;
  // A pick from the list is written at once: Save is for typed text, or a pick whose write was refused.
  const saveable = dirty && !(field.picked && error === undefined);
  const hintId = useId();
  const { contains } = Autocomplete.useFilter({ sensitivity: "base" });
  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(e) => {
        e.preventDefault();
        field.submit();
      }}
    >
      {named === null ? null : <span className="text-sm md:hidden">{named}</span>}
      <div className="flex flex-wrap items-center gap-2">
        <Autocomplete.Root
          // The stored id is no query: opened on it, the field lists every model, as a combobox shows its options.
          filter={(item: string, query: string) =>
            query === stored || contains(item, query) || contains(modelName(item), query)
          }
          items={items}
          onValueChange={(next, details) => {
            field.pick(next, details.reason === "item-press");
          }}
          openOnInputClick
          value={typed}
        >
          {/* The app's combobox: one bordered field, the list's chevron at its end. */}
          <InputGroup>
            {named === null ? null : (
              <InputGroupAddon className="max-w-[45%] text-foreground text-sm max-md:hidden">
                <Tip text={named}>
                  <span className="truncate">{named}</span>
                </Tip>
              </InputGroupAddon>
            )}
            <Autocomplete.Input
              aria-describedby={describedBy(hint !== null && hintId, rowIds)}
              aria-label={row.label}
              className={
                named === null
                  ? "font-mono placeholder:font-sans"
                  : "font-mono text-muted-foreground text-xs placeholder:font-sans"
              }
              disabled={disabled}
              placeholder={field.placeholder}
              render={<InputGroupInput />}
              title={typed}
            />
            <InputGroupAddon align="inline-end">
              <Autocomplete.Trigger
                aria-label="Show models"
                disabled={disabled}
                className="border-transparent bg-transparent data-popup-open:bg-transparent"
                render={<InputGroupButton size="icon-xs" variant="ghost" />}
              >
                <ChevronDownIcon className="text-muted-foreground" />
              </Autocomplete.Trigger>
            </InputGroupAddon>
          </InputGroup>
          <Autocomplete.Portal>
            <Autocomplete.Positioner align="start" className="isolate z-overlay" sideOffset={6}>
              <Autocomplete.Popup className="max-h-[min(18rem,var(--available-height))] w-max min-w-(--anchor-width) max-w-[min(calc(100vw-2rem),var(--available-width))] overflow-y-auto overscroll-none rounded-lg bg-popover p-1 text-popover-foreground shadow-md ring-1 ring-foreground/10">
                <Autocomplete.Empty className="px-2 py-1.5 text-muted-foreground text-sm empty:hidden">
                  {field.loading
                    ? "Reading the models…"
                    : "No listed model matches; Save keeps it as typed."}
                </Autocomplete.Empty>
                <Autocomplete.List>
                  {(group: ModelGroup) => (
                    <Autocomplete.Group items={group.items} key={group.label}>
                      {group.label === "" ? null : (
                        <Autocomplete.GroupLabel className="px-2 py-1.5 text-muted-foreground text-xs">
                          {group.label}
                        </Autocomplete.GroupLabel>
                      )}
                      <Autocomplete.Collection>
                        {(item: string) => (
                          <Autocomplete.Item
                            className="relative flex w-full cursor-default select-none flex-wrap items-baseline gap-x-2 rounded-md py-1 pr-2 pl-1.5 text-sm outline-hidden [overflow-wrap:anywhere] data-highlighted:bg-accent data-highlighted:text-accent-foreground pointer-coarse:min-h-11 pointer-coarse:content-center"
                            key={item}
                            value={item}
                          >
                            {item === off ? (
                              `${capitalise(item)}: never fall back`
                            ) : (
                              <>
                                <span>{modelName(item)}</span>{" "}
                                <span className="font-mono text-muted-foreground text-xs">
                                  {item}
                                </span>
                                {unforced.has(item) ? (
                                  <span className="basis-full text-muted-foreground text-xs">
                                    validated after the call
                                  </span>
                                ) : null}
                              </>
                            )}
                          </Autocomplete.Item>
                        )}
                      </Autocomplete.Collection>
                    </Autocomplete.Group>
                  )}
                </Autocomplete.List>
              </Autocomplete.Popup>
            </Autocomplete.Positioner>
          </Autocomplete.Portal>
        </Autocomplete.Root>
        {saveable ? (
          <>
            <Button disabled={disabled} size="sm" type="submit">
              Save
            </Button>
            <Button
              disabled={disabled}
              onClick={field.revert}
              size="sm"
              type="button"
              variant="ghost"
            >
              Revert
            </Button>
          </>
        ) : null}
      </div>
      {hint === null ? null : (
        <span className="text-muted-foreground text-xs" id={hintId}>
          {hint}
        </span>
      )}
      {/* A refused write leaves the pick as typed: say what the buttons beside the callout do. */}
      {saveable && error !== undefined ? (
        <span className="text-muted-foreground text-xs">Save tries again; Revert goes back.</span>
      ) : null}
    </form>
  );
}
