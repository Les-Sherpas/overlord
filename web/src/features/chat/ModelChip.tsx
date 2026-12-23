import { Popover } from "@base-ui/react/popover";
import { messageOf } from "@overlord/api/errors";
import type { ChipServed } from "@overlord/core/chat/served";
import { levelWord } from "@overlord/core/chat/thinking";
import { type ModelRow, useModelPicker } from "@overlord/core/chat/useModelPicker";
import { CpuIcon, SearchIcon } from "lucide-react";
import { type ComponentProps, type RefObject, useEffect, useId, useRef } from "react";
import { useHotkeys } from "react-hotkeys-hook";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Kbd } from "@/components/atoms/Kbd";
import { InputGroupAddon } from "@/components/molecules/InputGroup";
import {
  Combobox,
  ComboboxGroup,
  ComboboxInput,
  ComboboxItem,
  ComboboxLabel,
  ComboboxList,
} from "@/components/organisms/Combobox";
import { EffortPicker, ModelOptionText } from "@/components/organisms/ModelPicker";
import { ALT, ALT_NAME } from "./keys";
import { ChipChevron, type ChipTone, ChipValue, MetaChip } from "./MetaChip";
import { PopoverHeading, PopoverSurface } from "./PopoverSurface";

/** What the chip says: its two values, its fill, its accessible name's first sentences and its tooltip's first line. */
type ChipWords = {
  readonly value: string | null;
  /** Null: not known yet ("…"). */
  readonly level: string | null;
  /** False for a served model that takes no effort: no level to show. */
  readonly leveled: boolean;
  readonly provider: string | null;
  readonly tone: ChipTone;
  readonly label: string;
  readonly title: string | null;
};

/**
 * The chip's words: the session's model and level, or with `mimic/auto*` what Mimic served the last request with (its
 * model, its effort, and the fallback provider when one answered), the selector until Mimic logged one.
 */
function chipWords(
  live: string | null,
  thinking: string | null,
  { mode, served }: ChipServed,
): ChipWords {
  const level = thinking === null ? null : levelWord(thinking);
  const tone: ChipTone = mode === "chosen" ? "plain" : mode;
  if (served === null) {
    const auto =
      mode === "chosen" ? "" : " Mimic picks the model and effort; no request served yet.";
    return {
      label: `Model: ${live ?? "unknown"}. Thinking: ${level ?? "unknown"}.${auto}`,
      level,
      leveled: true,
      provider: null,
      title: mode === "chosen" ? null : "Mimic auto routing: no request served yet",
      tone,
      value: live,
    };
  }
  const effort = served.effort === null ? null : levelWord(served.effort);
  const at = effort === null ? "" : ` at ${effort}`;
  const via = served.provider === null ? "" : ` by fallback provider ${served.provider}`;
  return {
    label: `Model: ${live ?? "unknown"}, Mimic auto routing. Last request served${via} on ${served.model}${at}.`,
    level: effort,
    leveled: effort !== null,
    provider: served.provider,
    title:
      served.provider === null
        ? `Mimic auto routing: last request served on ${served.model}${at}`
        : `Mimic fell back to ${served.provider}: last request served on ${served.model}${at}`,
    tone,
    value: served.model,
  };
}

/**
 * The model and thinking chip: the model's name and the level ("claude-opus-5-5 · High"), the trigger of the one
 * popover. With `mimic/auto*` it shows what served the last request ("opus-5-5 · High") on the accent fill, and on the
 * info fill with the provider's name when a fallback provider served it.
 */
function ModelThinkingChip({
  live,
  served,
  thinking,
  ...props
}: Omit<ComponentProps<typeof MetaChip>, "children" | "label" | "tone"> & {
  /** The live model's name or ref, when the session reports one. */
  readonly live: string | null;
  readonly served: ChipServed;
  readonly thinking: string | null;
}) {
  const { label, level, leveled, provider, title, tone, value } = chipWords(live, thinking, served);
  const change = `Change model and thinking level (${ALT}P)`;
  return (
    <MetaChip
      {...props}
      label={`${label} Change model and thinking (${ALT_NAME}+P)`}
      title={title === null ? change : `${title}\n${change}`}
      tone={tone}
    >
      {/* On touch the glyph gives its room to the model's name, but only where ChipValue is visible. */}
      <CpuIcon
        aria-hidden="true"
        className="size-3.25 shrink-0 text-muted-foreground pointer-coarse:@min-[345px]:hidden"
      />
      <ChipValue>{value ?? "…"}</ChipValue>
      {/* A served model that takes no effort has no level: its dot goes with it. */}
      {leveled ? (
        <>
          <span aria-hidden="true" className="text-muted-foreground @max-composer-tight:hidden">
            ·
          </span>
          {/* One short word that stays down to a 360px phone, where the model's name is worth more than its level (the
              chip's name and the picker say it). */}
          <span className="shrink-0 capitalize @max-[400px]:hidden">{level ?? "…"}</span>
        </>
      ) : null}
      {provider === null ? null : (
        <>
          <span aria-hidden="true" className="text-muted-foreground @max-composer-tight:hidden">
            ·
          </span>
          <span className="max-w-24 min-w-0 shrink-0 truncate">{provider}</span>
        </>
      )}
      <ChipChevron />
    </MetaChip>
  );
}

/** One model row: its name, its ref, `current` on the live one, its roles' facts. */
function Row({ index, row }: { readonly index: number; readonly row: ModelRow }) {
  const ref = `${row.provider}/${row.id}`;
  const title = row.role === undefined ? row.name : `@${row.role}`;
  return (
    <ComboboxItem
      className="cursor-pointer aria-selected:bg-accent aria-selected:text-accent-foreground aria-selected:**:text-accent-foreground"
      index={index}
      value={row}
    >
      <ModelOptionText id={ref} label={title}>
        <span className="flex flex-wrap gap-x-2 text-xs text-muted-foreground empty:hidden">
          {row.current === true ? <span>current</span> : null}
          {row.roles?.map(({ role, label, auto }) => (
            <span key={role}>{auto === true ? `${label} (auto)` : label}</span>
          ))}
          {row.thinkingLevel === undefined ? null : (
            <span>thinking {levelWord(row.thinkingLevel)}</span>
          )}
          {row.overContext === true ? <span>too small for this conversation</span> : null}
        </span>
      </ModelOptionText>
    </ComboboxItem>
  );
}

function PickerFooter({
  chooseLevel,
  clearEffort,
  explicitEffort,
  levels,
  pending,
  pickHighlighted,
  pickedLevel,
  removedChoice,
  removedEffort,
}: {
  readonly chooseLevel: (level: string | null) => void;
  readonly clearEffort: () => void;
  readonly explicitEffort: boolean;
  readonly levels: readonly string[] | undefined;
  readonly pending: boolean;
  readonly pickHighlighted: () => void;
  readonly pickedLevel: string | null;
  readonly removedChoice: boolean;
  readonly removedEffort: boolean;
}) {
  return (
    <div className="flex shrink-0 flex-col gap-1.25 border-t border-border-faint px-2 py-1.5 text-xs">
      {removedChoice ? (
        <p className="text-muted-foreground" role="status">
          The selected model is no longer available. Pick another model.
        </p>
      ) : (
        <EffortPicker disabled={pending} levels={levels} onPick={chooseLevel} value={pickedLevel} />
      )}
      {explicitEffort && !removedChoice ? (
        <Button
          className="self-start"
          disabled={pending}
          onClick={clearEffort}
          size="dense"
          variant="outline"
        >
          Use model default
        </Button>
      ) : null}
      <Button
        className="self-end"
        disabled={pending || removedChoice || removedEffort}
        onClick={pickHighlighted}
        size="dense"
        variant="default"
      >
        {pending ? "Switching…" : "Switch model"}
      </Button>
    </div>
  );
}

/**
 * The session's model and thinking level: one chip in the bar and, anchored above it, one popover in the bar's grammar:
 * a search field, OMP's rows in a listbox, and the highlighted row's thinking steps. Enter or Switch model applies
 * the selection and gives focus back to the composer. Opened by the chip, Alt+P
 * (from the composer or the page; another field keeps its own) or `/model`; a click outside or Escape closes it, focus
 * back on the chip. The popover flips and shifts to stay inside the window, only the model list scrolls.
 */
export function ModelChip({
  composer,
  disabled,
  live,
  onClose,
  onOpen,
  open,
  project,
  query,
  served,
  session,
  setQuery,
  thinking,
}: {
  readonly composer: RefObject<HTMLTextAreaElement | null>;
  readonly disabled: boolean;
  /** The live model's name or ref, when the session reports one. */
  readonly live: string | null;
  readonly onClose: () => void;
  readonly onOpen: () => void;
  readonly open: boolean;
  readonly project: string;
  readonly query: string;
  readonly session: string;
  readonly served: ChipServed;
  readonly setQuery: (query: string) => void;
  readonly thinking: string | null;
}) {
  // A close the user asked for (Escape, a click outside) gives focus back to the chip; the close a switch makes, to the
  // composer, where the next message is written.
  const dismissing = useRef(false);
  const afterSwitch = useRef(false);
  const models = useModelPicker(session, project, {
    disabled,
    onOpenChange: (next) => {
      if (next) {
        onOpen();
      } else {
        afterSwitch.current = !dismissing.current;
        onClose();
      }
    },
    onQueryChange: setQuery,
    open,
    query,
  });
  const { at, pending, recent, row, rows, total } = models;
  const list = useId();
  const active = row === undefined ? undefined : `${list}-${at}`;
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (open && active !== undefined) {
      document.getElementById(active)?.scrollIntoView?.({ block: "nearest" });
    }
  }, [active, open]);
  const dismiss = () => {
    dismissing.current = true;
    models.changeOpen(false);
    dismissing.current = false;
  };

  // Alt+P by its place on the keyboard. Another field keeps its own Alt+P (⌥P types π on a Mac); the composer and the
  // page itself open the picker.
  useHotkeys(
    "alt+p",
    (event) => {
      event.preventDefault();
      if (!open) {
        models.changeOpen(true);
      }
    },
    {
      enableOnFormTags: ["textarea"],
      enabled: (event) =>
        !disabled &&
        (!(event.target instanceof HTMLTextAreaElement) || event.target === composer.current),
    },
  );

  const onKeyDown: ComponentProps<typeof ComboboxInput>["onKeyDown"] = (event) => {
    if (event.nativeEvent.isComposing) {
      event.preventBaseUIHandler();
      return;
    }
    // This combobox stages a model and its effort. The arrows move the draft even after a
    // pointer pick (not just Base UI's virtual focus), and Enter applies that draft.
    switch (event.key) {
      case "ArrowDown":
      case "ArrowUp":
        event.preventBaseUIHandler();
        event.preventDefault();
        models.moveHighlight(event.key === "ArrowDown" ? 1 : -1);
        break;
      case "Enter":
        event.preventBaseUIHandler();
        event.preventDefault();
        models.pickHighlighted();
        break;
      case "Escape":
        // The search field's Escape is the picker's alone: nothing else on the page closes on it.
        event.preventBaseUIHandler();
        event.preventDefault();
        event.stopPropagation();
        dismiss();
        break;
    }
  };
  const group = (label: string, shown: readonly ModelRow[], offset: number, heading: boolean) => (
    <ComboboxGroup aria-label={heading ? undefined : label}>
      {heading ? <ComboboxLabel>{label}</ComboboxLabel> : null}
      {shown.map((item, index) => (
        <Row
          index={offset + index}
          key={JSON.stringify([item.provider, item.id, item.role])}
          row={item}
        />
      ))}
    </ComboboxGroup>
  );
  return (
    <Popover.Root
      onOpenChange={(next) => (next ? models.changeOpen(true) : dismiss())}
      open={open && !disabled}
    >
      <Popover.Trigger
        disabled={disabled}
        render={<ModelThinkingChip live={live} served={served} thinking={thinking} />}
      />
      <Popover.Portal>
        <Popover.Positioner
          align="start"
          className="isolate z-overlay"
          // Above the chip always: a short window shrinks the model list rather than move the panel off the chip.
          collisionAvoidance={{ fallbackAxisSide: "none", side: "none" }}
          collisionPadding={8}
          side="top"
          sideOffset={6}
        >
          <Popover.Popup
            finalFocus={() => {
              const toComposer = afterSwitch.current;
              afterSwitch.current = false;
              return toComposer ? composer.current : true;
            }}
            // On touch the search waits for a tap: focusing it would raise the keyboard over the list the owner came for.
            initialFocus={() =>
              globalThis.matchMedia?.("(pointer: coarse)").matches === true ? true : search.current
            }
            render={
              <PopoverSurface
                className="flex max-h-(--available-height) w-80 max-w-(--available-width) flex-col overflow-y-auto outline-hidden"
                label="Model and thinking"
              />
            }
          >
            <PopoverHeading
              keys={
                <>
                  <Kbd variant="hint">{ALT}</Kbd>
                  <Kbd variant="hint">P</Kbd>
                </>
              }
            >
              Model and thinking
            </PopoverHeading>
            <Combobox<ModelRow>
              // The enclosing popover owns dismissal and focus. OMP owns filtering and ordering.
              filter={null}
              highlightItemOnHover={false}
              id={list}
              inline
              inputValue={query}
              items={rows}
              open={open && !disabled}
              readOnly={pending}
              value={row ?? null}
              onInputValueChange={(next, details) => {
                if (details.reason === "input-change") {
                  models.changeQuery(next);
                }
              }}
              onValueChange={(next, details) => {
                if (next !== null) {
                  models.stage(next);
                }
                // A model pick updates the draft, not the live model or the query.
                details.cancel();
              }}
            >
              <ComboboxInput
                aria-activedescendant={active}
                aria-label="Search models"
                className="mx-1 mb-1 w-auto shrink-0"
                onKeyDown={onKeyDown}
                placeholder="Search models or @ roles"
                ref={search}
                showTrigger={false}
              >
                <InputGroupAddon>
                  <SearchIcon aria-hidden="true" />
                </InputGroupAddon>
              </ComboboxInput>
              <ComboboxList
                aria-label="Models"
                className="max-h-72 min-h-16 overflow-y-auto overscroll-contain"
              >
                {recent > 0 ? group("Recent", rows.slice(0, recent), 0, true) : null}
                {rows.length > recent
                  ? group(
                      query.trim() === "" ? "All models" : "Matches",
                      rows.slice(recent),
                      recent,
                      recent > 0,
                    )
                  : null}
              </ComboboxList>
            </Combobox>
            {models.listError === null ? null : (
              <ErrorLine className="shrink-0 px-2 py-1" size="xs">
                {messageOf(models.listError)}
              </ErrorLine>
            )}
            {models.switchError === null ? null : (
              <ErrorLine className="shrink-0 px-2 py-1" size="xs">
                {messageOf(models.switchError)}
              </ErrorLine>
            )}
            {!models.loaded || rows.length > 0 ? null : (
              <p className="shrink-0 px-2 py-1 text-xs text-muted-foreground">
                {query.trim() === "" ? "No models are available." : `No model matches “${query}”.`}
              </p>
            )}
            {!models.loaded && models.listError === null ? (
              <p className="px-2 py-1 text-xs text-muted-foreground" role="status">
                Loading models…
              </p>
            ) : null}
            {total > rows.length ? (
              <p className="px-2 py-1 text-xs text-muted-foreground">
                Showing {rows.length} of {total}. Search to narrow the list.
              </p>
            ) : null}
            {rows.length > 0 || models.removedChoice ? <PickerFooter {...models} /> : null}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
