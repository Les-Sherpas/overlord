import { Popover } from "@base-ui/react/popover";
import { messageOf } from "@overlord/api/errors";
import type { ChipServed } from "@overlord/core/chat/served";
import { levelWord } from "@overlord/core/chat/thinking";
import {
  type ModelRow,
  type PickerThinkingLevel,
  useModelPicker,
} from "@overlord/core/chat/useModelPicker";
import { cn } from "cn";
import { CpuIcon, SearchIcon } from "lucide-react";
import {
  type ComponentProps,
  type KeyboardEvent,
  type RefObject,
  useEffect,
  useId,
  useRef,
} from "react";
import { useHotkeys } from "react-hotkeys-hook";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Kbd } from "@/components/atoms/Kbd";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { Tip } from "@/components/atoms/Tooltip";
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
function Row({
  at,
  id,
  onPick,
  pending,
  row,
}: {
  readonly at: boolean;
  readonly id: string;
  readonly onPick: () => void;
  readonly pending: boolean;
  readonly row: ModelRow;
}) {
  const ref = `${row.provider}/${row.id}`;
  const title = row.role === undefined ? row.name : `@${row.role}`;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the combobox keeps focus and highlights these options with its arrow keys.
    <div
      aria-disabled={pending}
      aria-selected={at}
      className={cn(
        "flex cursor-pointer flex-wrap items-baseline gap-x-1.75 rounded-md px-2 py-1.25 text-(length:--text-sm)",
        "pointer-coarse:min-h-11 pointer-coarse:py-3",
        at && "bg-accent text-accent-foreground",
      )}
      id={id}
      onClick={onPick}
      onMouseDown={(event) => event.preventDefault()}
      role="option"
      tabIndex={-1}
    >
      <Tip text={title}>
        <span className="max-w-full min-w-0 truncate">{title}</span>
      </Tip>
      <span className="min-w-0 truncate font-mono text-(length:--text-2xs) text-muted-foreground">
        {ref}
      </span>
      {row.current === true ? (
        <span className="ml-auto text-(length:--text-2xs) text-muted-foreground">current</span>
      ) : null}
      {row.roles?.map(({ role, label, auto }) => (
        <span className="text-(length:--text-2xs) text-muted-foreground" key={role}>
          {auto === true ? `${label} (auto)` : label}
        </span>
      ))}
      {row.thinkingLevel === undefined ? null : (
        <span className="text-(length:--text-2xs) text-muted-foreground">
          thinking {levelWord(row.thinkingLevel)}
        </span>
      )}
      {row.overContext === true ? (
        <span className="text-(length:--text-2xs) text-muted-foreground">
          too small for this conversation
        </span>
      ) : null}
    </div>
  );
}

function PickerFooter({
  chooseLevel,
  levels,
  pending,
  pickHighlighted,
  pickedLevel,
}: {
  readonly chooseLevel: (level: PickerThinkingLevel) => void;
  readonly levels: readonly PickerThinkingLevel[] | undefined;
  readonly pending: boolean;
  readonly pickHighlighted: () => void;
  readonly pickedLevel: PickerThinkingLevel | undefined;
}) {
  return (
    <div className="flex shrink-0 flex-col gap-1.25 border-t border-border-faint px-2 py-1.5 text-xs">
      {levels === undefined || levels.length === 0 ? null : (
        <fieldset className="min-w-0">
          <legend className="mb-1.25">Thinking level</legend>
          <div className="flex w-full flex-wrap gap-px rounded-md bg-muted p-0.5">
            {levels.map((level) => {
              const checked = level === pickedLevel;
              return (
                <Button
                  aria-pressed={checked}
                  className={cn(
                    "h-6 flex-auto rounded-sm px-1.5 text-(length:--text-2xs) font-medium pointer-coarse:h-11",
                    checked
                      ? "bg-card text-foreground shadow-xs"
                      : "text-muted-foreground hover:bg-transparent hover:text-foreground",
                  )}
                  disabled={pending}
                  key={level}
                  onClick={() => chooseLevel(level)}
                  size="inline"
                  variant="ghost"
                >
                  {levelWord(level)}
                </Button>
              );
            })}
          </div>
        </fieldset>
      )}
      <Button
        className="self-end"
        disabled={pending}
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
  const { at, pending, recent, rows, total } = models;
  const list = useId();
  const active = rows.length === 0 ? undefined : `${list}-${at}`;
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
    if (event.nativeEvent.isComposing) {
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      models.moveHighlight(event.key === "ArrowDown" ? 1 : -1);
    } else if (event.key === "Enter") {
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
        <SectionHeading aria-hidden="true" as="div" className="px-2 pt-1" size="2xs">
          {label}
        </SectionHeading>
      ) : null}
      {shown.map((row, index) => (
        <Row
          at={offset + index === at}
          id={`${list}-${offset + index}`}
          key={JSON.stringify([row.provider, row.id, row.role])}
          onPick={() => models.highlightRow(offset + index)}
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
            <div className="mx-1 mb-1.25 flex h-7 shrink-0 items-center gap-1.75 rounded-md px-2 text-xs text-subtle-foreground ring-1 ring-border ring-inset pointer-coarse:h-11">
              <SearchIcon aria-hidden="true" className="size-3.25 shrink-0" />
              <input
                aria-activedescendant={active}
                aria-autocomplete="list"
                aria-controls={list}
                aria-expanded={rows.length > 0}
                aria-haspopup="listbox"
                aria-label="Search models"
                className="min-w-0 flex-1 bg-transparent text-xs text-foreground outline-none placeholder:text-subtle-foreground"
                onChange={(event) => models.changeQuery(event.target.value)}
                onKeyDown={onKeyDown}
                placeholder="Search models or @ roles"
                readOnly={pending}
                ref={search}
                role="combobox"
                value={query}
              />
            </div>
            <div
              aria-label="Models"
              className="max-h-72 min-h-16 overflow-y-auto overscroll-contain"
              id={list}
              role="listbox"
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
            {rows.length > 0 ? <PickerFooter {...models} /> : null}
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
}
