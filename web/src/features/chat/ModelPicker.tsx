import { Popover } from "@base-ui/react/popover";
import { messageOf } from "@overlord/api/errors";
import type { ChipServed } from "@overlord/core/chat/served";
import { levelWord, type ThinkingLevel } from "@overlord/core/chat/thinking";
import { type ModelRow, rowFacts, useModelPicker } from "@overlord/core/chat/useModelPicker";
import { cn } from "cn";
import { CpuIcon, SearchIcon } from "lucide-react";
import { type ComponentProps, type KeyboardEvent, type RefObject, useId, useRef } from "react";
import { useHotkeys } from "react-hotkeys-hook";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import { ALT, ALT_NAME } from "./keys";
import { ChipChevron, type ChipTone, ChipValue, MetaChip } from "./MetaChip";
import { modelPickerText } from "./ModelPicker.i18n";
import { PopoverHeading, PopoverKey, PopoverSurface } from "./PopoverSurface";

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
  thinking: ThinkingLevel,
  { mode, served }: ChipServed,
): ChipWords {
  const level = thinking.current === null ? null : levelWord(thinking.current);
  const tone: ChipTone = mode === "chosen" ? "plain" : mode;
  if (served === null) {
    const auto = mode === "chosen" ? "" : modelPickerText("autoNote");
    return {
      label: modelPickerText("chosenLabel", {
        auto,
        level: level ?? modelPickerText("unknown"),
        model: live ?? modelPickerText("unknown"),
      }),
      level,
      leveled: true,
      provider: null,
      title: mode === "chosen" ? null : modelPickerText("autoTitleNone"),
      tone,
      value: live,
    };
  }
  const effort = served.effort === null ? null : levelWord(served.effort);
  const at = effort === null ? "" : modelPickerText("at", { effort });
  const via = served.provider === null ? "" : modelPickerText("via", { provider: served.provider });
  return {
    label: modelPickerText("servedLabel", {
      at,
      model: live ?? modelPickerText("unknown"),
      served: served.model,
      via,
    }),
    level: effort,
    leveled: effort !== null,
    provider: served.provider,
    title:
      served.provider === null
        ? modelPickerText("servedTitle", { at, served: served.model })
        : modelPickerText("fallbackTitle", { at, provider: served.provider, served: served.model }),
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
  readonly thinking: ThinkingLevel;
}) {
  const { label, level, leveled, provider, title, tone, value } = chipWords(live, thinking, served);
  const change = modelPickerText("change", { key: ALT });
  return (
    <MetaChip
      {...props}
      label={modelPickerText("changeLabel", { key: ALT_NAME, label })}
      title={title === null ? change : `${title}\n${change}`}
      tone={tone}
    >
      {/* On touch the chip's room goes to the model's name: the chip's place in the row says what it is. Under 300px of
          row the name goes (`ChipValue`), and the glyph comes back, so the chip is never an empty box. */}
      <CpuIcon
        aria-hidden="true"
        className="size-3.25 shrink-0 text-muted-foreground pointer-coarse:@min-[300px]:hidden"
      />
      <ChipValue>{value ?? "…"}</ChipValue>
      {/* A served model that takes no effort has no level: its dot goes with it. */}
      {leveled ? (
        <>
          <span aria-hidden="true" className="text-muted-foreground @max-[495px]:hidden">
            ·
          </span>
          {/* One short word that stays down to a 360px phone, where the model's name is worth more than its level (the
              chip's name and the picker say it). */}
          <span className="shrink-0 capitalize @max-[400px]:hidden">{level ?? "…"}</span>
        </>
      ) : null}
      {provider === null ? null : (
        <>
          <span aria-hidden="true" className="text-muted-foreground @max-[495px]:hidden">
            ·
          </span>
          <span className="max-w-24 min-w-0 shrink-0 truncate">{provider}</span>
        </>
      )}
      <ChipChevron />
    </MetaChip>
  );
}

const HEADING =
  "px-2 text-(length:--text-2xs) font-semibold tracking-[0.025em] text-muted-foreground uppercase";

/** One model row: its name, its ref, `current` on the live one, its roles' facts. */
function Row({
  at,
  id,
  onPick,
  pending,
  row,
}: {
  readonly at: boolean;
  readonly id: string;
  readonly onPick: (row: ModelRow) => void;
  readonly pending: boolean;
  readonly row: ModelRow;
}) {
  const facts = rowFacts(row);
  const ref = `${row.provider}/${row.id}`;
  return (
    <div
      aria-disabled={pending}
      aria-selected={at}
      className={cn(
        "flex cursor-default flex-wrap items-baseline gap-x-1.75 rounded-md px-2 py-1.25 text-(length:--text-sm)",
        "pointer-coarse:min-h-11 pointer-coarse:py-3",
        at && "bg-accent text-accent-foreground",
        row.overContext === true && "text-muted-foreground",
      )}
      id={id}
      onMouseDown={(event) => {
        event.preventDefault();
        onPick(row);
      }}
      role="option"
      tabIndex={-1}
    >
      <span className="max-w-full min-w-0 truncate" title={row.name ?? row.id}>
        {row.name ?? row.id}
      </span>
      {row.name === undefined || row.name === row.id ? null : (
        <span className="min-w-0 truncate font-mono text-(length:--text-2xs) text-muted-foreground">
          {ref}
        </span>
      )}
      {row.current === true ? (
        <span className="ml-auto text-(length:--text-2xs) text-muted-foreground">
          {modelPickerText("current")}
        </span>
      ) : null}
      {facts === "" ? null : (
        <span className="min-w-0 truncate text-(length:--text-2xs) text-muted-foreground">
          {facts}
        </span>
      )}
    </div>
  );
}

/**
 * The session's model and thinking level: one chip in the bar and, anchored above it, one popover in the bar's grammar:
 * a search field, the models (Recent first) as a listbox, then the thinking levels as a row of radios. Enter switches
 * to the highlighted model and gives focus back to the composer; a level switches at once. Opened by the chip, Alt+P
 * (from the composer or the page; another field keeps its own) or `/model`; a click outside or Escape closes it, focus
 * back on the chip. The popover flips and shifts to stay inside the window, only the model list scrolls.
 */
export function ModelPicker({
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
  readonly thinking: ThinkingLevel;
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
  const { at, pending, recent, rows } = models;
  const list = useId();
  const search = useRef<HTMLInputElement>(null);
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
      onOpen();
    },
    {
      enableOnFormTags: ["textarea"],
      enabled: (event) =>
        !disabled &&
        (!(event.target instanceof HTMLTextAreaElement) || event.target === composer.current),
    },
  );

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      models.moveHighlight(event.key === "ArrowDown" ? 1 : -1);
    } else if (event.key === "Enter" && !event.nativeEvent.isComposing) {
      event.preventDefault();
      models.pickHighlighted();
    } else if (event.key === "Escape") {
      // The search field's Escape is the picker's alone: nothing else on the page closes on it.
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    }
  };
  const group = (label: string, shown: readonly ModelRow[], offset: number, heading: boolean) => (
    // biome-ignore lint/a11y/useSemanticElements: a listbox groups its options with role group; a fieldset groups form fields.
    <div aria-label={label} role="group">
      {heading ? (
        <div aria-hidden="true" className={cn(HEADING, "pt-1")}>
          {label}
        </div>
      ) : null}
      {shown.map((row, index) => (
        <Row
          at={offset + index === at}
          id={`${list}-${offset + index}`}
          key={`${row.provider}/${row.id}/${row.role ?? ""}`}
          onPick={models.pick}
          pending={pending}
          row={row}
        />
      ))}
    </div>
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
                label={modelPickerText("modelAndThinking")}
              />
            }
          >
            <PopoverHeading
              keys={
                <>
                  <PopoverKey>{ALT}</PopoverKey>
                  <PopoverKey>P</PopoverKey>
                </>
              }
            >
              {modelPickerText("modelAndThinking")}
            </PopoverHeading>
            <div className="mx-1 mb-1.25 flex h-7 shrink-0 items-center gap-1.75 rounded-md px-2 text-xs text-subtle-foreground ring-1 ring-border ring-inset pointer-coarse:h-11">
              <SearchIcon aria-hidden="true" className="size-3.25 shrink-0" />
              <input
                aria-activedescendant={rows.length === 0 ? undefined : `${list}-${at}`}
                aria-autocomplete="list"
                aria-controls={list}
                aria-expanded={rows.length > 0}
                aria-haspopup="listbox"
                aria-label={modelPickerText("searchModels")}
                className="min-w-0 flex-1 bg-transparent text-xs text-foreground outline-none placeholder:text-subtle-foreground"
                onChange={(event) => models.changeQuery(event.target.value)}
                onKeyDown={onKeyDown}
                placeholder={modelPickerText("searchModels")}
                ref={search}
                role="combobox"
                value={query}
              />
            </div>
            <div
              aria-label={modelPickerText("models")}
              className="max-h-72 min-h-16 overflow-y-auto overscroll-contain"
              id={list}
              role="listbox"
            >
              {recent > 0 ? group(modelPickerText("recent"), rows.slice(0, recent), 0, true) : null}
              {rows.length > recent
                ? group(modelPickerText("allModels"), rows.slice(recent), recent, recent > 0)
                : null}
            </div>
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
                {query.trim() === ""
                  ? modelPickerText("noModels")
                  : modelPickerText("noModelMatch", { query })}
              </p>
            )}
            <div aria-hidden="true" className="mx-1.5 my-1 h-px shrink-0 bg-border-faint" />
            <div className="flex shrink-0 flex-col gap-1.25 px-2 py-1.25 text-[length:calc(12.5px*var(--type-scale))]">
              <span>{modelPickerText("thinking")}</span>
              <div
                aria-label={modelPickerText("thinkingLevel")}
                className="flex w-full flex-wrap gap-px rounded-md bg-muted p-0.5"
                role="radiogroup"
              >
                {thinking.levels.map((level) => {
                  const checked = level === thinking.current;
                  return (
                    <Button
                      aria-checked={checked}
                      className={cn(
                        "h-6 flex-auto rounded-sm px-1.5 text-(length:--text-2xs) font-medium pointer-coarse:h-11",
                        checked
                          ? "bg-card text-foreground shadow-xs"
                          : "text-muted-foreground hover:bg-transparent hover:text-foreground",
                      )}
                      disabled={thinking.pending}
                      key={level}
                      onClick={() => thinking.choose(level)}
                      role="radio"
                      size="xs"
                      variant="ghost"
                    >
                      {levelWord(level)}
                    </Button>
                  );
                })}
              </div>
            </div>
            {thinking.error === null ? null : (
              <ErrorLine className="shrink-0 px-2 pb-1" size="xs">
                {thinking.error}
              </ErrorLine>
            )}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
