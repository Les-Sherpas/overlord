/**
 * A todo's priority and state, changed where they are read: the Inbox's cells (a phone's card draws the same cells),
 * the side panel's chips and the selection bar. Closed, a picker is the badge itself, its chevron showing only on hover,
 * focus or while open, so the columns stay calm; open, it lists every level or state the user can set, each with its mark,
 * the current one checked. A pick saves at once (drawn before overlordd answers, put back on a refusal) with Undo in
 * its toast; the rows re-sort with the refetch, after the menu has closed. A click on a picker never opens the todo's
 * panel: the row keeps that.
 */

import type { Todo } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { MARKS } from "@overlord/core/inbox/actionTips";
import { LEVELS } from "@overlord/core/inbox/filters";
import { type Closing, levelName, type OpenMark, type RowHooks } from "@overlord/core/inbox/marks";
import { levelOf, stateOf, usePickLevel, usePickState } from "@overlord/core/inbox/pickers";
import { usePanel } from "@overlord/core/panel/context";
import { stateWord } from "@overlord/core/vocab";
import { cn } from "cn";
import {
  ChartNoAxesColumnIncreasingIcon,
  ChevronDownIcon,
  CircleDashedIcon,
  CircleDotIcon,
  type LucideIcon,
} from "lucide-react";
import type { ReactElement, ReactNode } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { MARK_ICONS } from "./actionGroups";
import { LevelBadge, TodoStateBadge } from "./badges";
import { pickersText } from "./pickers.i18n";

/** Where a picker sits: a table cell (the chevron on hover only) or the side panel's chips (the chevron always). */
type Variant = "cell" | "chip";

/** A state the user can pick: its mark and its colour, the closing ones as their `⋯` entries draw them. */
type StateChoice = {
  readonly state: OpenMark | Closing;
  readonly icon: LucideIcon;
  readonly tone: "default" | "success" | "destructive";
};

/** The states a picker offers, in the user's order: the open ones, then the marks that close a todo. */
const STATE_OPTIONS: readonly StateChoice[] = [
  { icon: CircleDashedIcon, state: "new", tone: "default" },
  { icon: CircleDotIcon, state: "in_progress", tone: "default" },
  ...MARKS.map(({ state, tone }) => ({ icon: MARK_ICONS[state], state, tone })),
];

const TONE_TEXT = {
  default: "",
  destructive: "text-destructive",
  success: "text-ok",
} as const;

/**
 * Why a state the picker does not offer is the todo's: something else set it, and only that undoes it here (Undo, or
 * a pick of another state).
 */
const SET_ELSEWHERE: Readonly<
  Record<string, "elsewhereAsk" | "elsewhereDelegating" | "elsewhereError" | "elsewherePostponed">
> = {
  ask: "elsewhereAsk",
  delegating: "elsewhereDelegating",
  error: "elsewhereError",
  postponed: "elsewherePostponed",
};

/** One state as a menu option draws it: its mark in its colour, then its word. */
function StateOption({ option, vocab }: { readonly option: StateChoice; readonly vocab: Vocab }) {
  const Icon = option.icon;
  return (
    <span className={cn("inline-flex items-center gap-2", TONE_TEXT[option.tone])}>
      <Icon aria-hidden="true" className="size-4" />
      <span className="first-letter:uppercase">{stateWord(vocab, "todo", option.state)}</span>
    </span>
  );
}

/**
 * A picker's closed face: the badge on a bare button, no border or fill at rest so the column stays quiet; a hover,
 * focus or open menu gives it a soft fill and shows its chevron (the side panel's chip shows it always). `label` names
 * it for a screen reader ("Priority of Lunch: high"). The row opens its todo on a click: the button keeps its own.
 */
function Face({
  label,
  variant,
  children,
  ...props
}: React.ComponentProps<"button"> & {
  readonly label: string;
  readonly variant: Variant;
  readonly children: ReactNode;
}) {
  return (
    <button
      type="button"
      {...props}
      aria-label={label}
      className={cn(
        "group/picker inline-flex min-h-7 max-w-full cursor-pointer items-center gap-1 rounded-md px-1.5 py-0.5 text-left transition-colors duration-150 outline-none select-none hover:bg-muted focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-ring data-popup-open:bg-muted hover:[&_.text-subtle-foreground]:text-muted-foreground data-popup-open:[&_.text-subtle-foreground]:text-muted-foreground",
        // A touch cell is drawn 24px tall so a phone's second line stays one line; its hit area is the 44px an invisible
        // `after` reaches. The panel's chip has room, and grows.
        variant === "cell"
          ? "-ml-1.5 max-md:ml-0 max-md:px-0 pointer-coarse:relative pointer-coarse:min-h-6 pointer-coarse:after:absolute pointer-coarse:after:top-1/2 pointer-coarse:after:left-1/2 pointer-coarse:after:h-11 pointer-coarse:after:w-11 pointer-coarse:after:min-w-full pointer-coarse:after:-translate-1/2"
          : "pointer-coarse:min-h-11 pointer-coarse:min-w-11",
      )}
      onClick={(event) => {
        event.stopPropagation();
        props.onClick?.(event);
      }}
    >
      {children}
      <ChevronDownIcon
        aria-hidden="true"
        className={cn(
          "size-3 shrink-0 text-muted-foreground transition-opacity duration-150",
          variant === "cell"
            ? "opacity-0 group-hover/picker:opacity-100 group-focus-visible/picker:opacity-100 group-data-popup-open/picker:opacity-100 pointer-coarse:opacity-60 max-md:hidden"
            : "opacity-70",
        )}
      />
    </button>
  );
}

/** The menu a picker opens: its heading, then its options as one radio group, the current value checked. */
function PickerMenu({
  title,
  face,
  value,
  onPick,
  children,
}: {
  readonly title: string;
  readonly face: ReactElement;
  readonly value: string;
  readonly onPick: (value: string) => void;
  readonly children: ReactNode;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger render={face} />
      <DropdownMenuContent
        align="start"
        className="w-auto min-w-44 [&_.text-subtle-foreground]:text-muted-foreground"
      >
        <DropdownMenuGroup>
          <DropdownMenuLabel>{title}</DropdownMenuLabel>
          <DropdownMenuRadioGroup
            onValueChange={(next: string) => {
              if (next !== value) {
                onPick(next);
              }
            }}
            value={value}
          >
            {children}
          </DropdownMenuRadioGroup>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** The levels as a picker's options, each with its mark; also the selection bar's Priority menu. */
function LevelOptions() {
  return LEVELS.map((level) => (
    <DropdownMenuRadioItem closeOnClick key={level} value={level}>
      <LevelBadge level={level} none="named" />
    </DropdownMenuRadioItem>
  ));
}

/** The states as a picker's options; `current`, when the user cannot pick it, first, checked and disabled with why. */
function StateOptions({
  vocab,
  current,
}: {
  readonly vocab: Vocab;
  readonly current: string | null;
}) {
  const key = current === null ? undefined : SET_ELSEWHERE[current];
  const why = key === undefined ? undefined : pickersText(key);
  return (
    <>
      {current === null || why === undefined ? null : (
        <DropdownMenuRadioItem className="flex-col items-start gap-0.5" disabled value={current}>
          <span className="first-letter:uppercase">{stateWord(vocab, "todo", current)}</span>
          <span className="text-xs text-muted-foreground">{why}</span>
        </DropdownMenuRadioItem>
      )}
      {STATE_OPTIONS.map((option) => (
        <DropdownMenuRadioItem closeOnClick key={option.state} value={option.state}>
          <StateOption option={option} vocab={vocab} />
        </DropdownMenuRadioItem>
      ))}
    </>
  );
}

/** A todo's priority, changed in place: the Inbox's Priority cell and the side panel's level chip. */
export function LevelPicker({
  todo,
  variant = "cell",
}: {
  readonly todo: Todo;
  readonly variant?: Variant;
}) {
  const pick = usePickLevel(todo);
  return (
    <PickerMenu
      face={
        <Face
          label={pickersText("priorityOf", { level: levelName(todo.level), title: todo.title })}
          variant={variant}
        >
          <LevelBadge brief={variant === "cell"} level={todo.level} none="bars" />
        </Face>
      }
      onPick={pick}
      title={pickersText("priority")}
      value={todo.level}
    >
      <LevelOptions />
    </PickerMenu>
  );
}

/**
 * A todo's state, changed in place: the Inbox's State cell and the side panel's state chip. A closing pick (done,
 * cancelled, stale, noise) is the `⋯` menu's own mark: the row leaves the list at once (`onLeave`). What a state sets
 * off besides (Investigate's ticket, a commitment's reply) stays with the `⋯` menu and the panel's
 * buttons: here a state is only a state.
 */
export function StatePicker({
  todo,
  variant = "cell",
  onLeave,
  onStay,
}: RowHooks & {
  readonly todo: Todo;
  readonly variant?: Variant;
}) {
  const { vocab } = usePanel();
  const pick = usePickState(todo, { onLeave, onStay });
  return (
    <PickerMenu
      face={
        <Face
          label={pickersText("stateOf", {
            state: stateWord(vocab, "todo", todo.state),
            title: todo.title,
          })}
          variant={variant}
        >
          <TodoStateBadge state={todo.state} vocab={vocab} />
        </Face>
      }
      onPick={pick}
      title={pickersText("state")}
      value={todo.state}
    >
      <StateOptions current={todo.state} vocab={vocab} />
    </PickerMenu>
  );
}

/** One of the selection bar's menus: `children` are its options, each pick applies (`onPick`) whatever some already hold. */
function BulkMenu({
  menuSide,
  label,
  Icon,
  onPick,
  children,
}: {
  readonly menuSide: "bottom" | "top";
  readonly label: string;
  readonly Icon: LucideIcon;
  readonly onPick: (value: string) => void;
  readonly children: ReactNode;
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button size="sm" variant="outline">
            <Icon aria-hidden="true" data-icon="inline-start" />
            {label}
            <ChevronDownIcon data-icon="inline-end" />
          </Button>
        }
      />
      <DropdownMenuContent
        align="start"
        className="w-auto min-w-44 [&_.text-subtle-foreground]:text-muted-foreground"
        side={menuSide}
      >
        <DropdownMenuGroup>
          <DropdownMenuLabel>{label}</DropdownMenuLabel>
          {/* No value: a selection holds several, and each pick applies, whatever some already hold. */}
          <DropdownMenuRadioGroup onValueChange={(v: string) => onPick(v)} value={null}>
            {children}
          </DropdownMenuRadioGroup>
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** What a pick of the bulk bar's Priority or State menu applies: the option's value read back as a level or a state. */
function bulkPicks(
  onLevel: (level: Todo["level"]) => void,
  onState: (state: OpenMark | Closing) => void,
) {
  return {
    level: (v: string) => {
      const level = levelOf(v);
      if (level !== undefined) {
        onLevel(level);
      }
    },
    state: (v: string) => {
      const state = stateOf(v);
      if (state !== undefined) {
        onState(state);
      }
    },
  };
}

/**
 * The selection bar's Priority and State: the same options as a row's pickers, over every chosen todo (`bulkAct`, one
 * call per todo a pick would change, under one toast with Undo).
 */
export function BulkPickers({
  menuSide,
  onLevel,
  onState,
}: {
  readonly menuSide: "bottom" | "top";
  readonly onLevel: (level: Todo["level"]) => void;
  readonly onState: (state: OpenMark | Closing) => void;
}) {
  const { vocab } = usePanel();
  const picks = bulkPicks(onLevel, onState);
  return (
    <fieldset
      aria-label={pickersText("set")}
      className="flex min-w-0 flex-wrap items-center gap-1.5"
    >
      <BulkMenu
        Icon={ChartNoAxesColumnIncreasingIcon}
        label={pickersText("priority")}
        menuSide={menuSide}
        onPick={picks.level}
      >
        <LevelOptions />
      </BulkMenu>
      <BulkMenu
        Icon={CircleDotIcon}
        label={pickersText("state")}
        menuSide={menuSide}
        onPick={picks.state}
      >
        <StateOptions current={null} vocab={vocab} />
      </BulkMenu>
    </fieldset>
  );
}

/** A phone's More menu holds Priority and State as submenus, the same options and the same picks as `BulkPickers`. */
export function BulkSubmenus({
  onLevel,
  onState,
}: {
  readonly onLevel: (level: Todo["level"]) => void;
  readonly onState: (state: OpenMark | Closing) => void;
}) {
  const { vocab } = usePanel();
  const picks = bulkPicks(onLevel, onState);
  return (
    <>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        <DropdownMenuLabel>{pickersText("setForAll")}</DropdownMenuLabel>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <ChartNoAxesColumnIncreasingIcon aria-hidden="true" />
            {pickersText("priority")}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="[&_.text-subtle-foreground]:text-muted-foreground">
            <DropdownMenuRadioGroup onValueChange={picks.level} value={null}>
              <LevelOptions />
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <CircleDotIcon aria-hidden="true" />
            {pickersText("state")}
          </DropdownMenuSubTrigger>
          <DropdownMenuSubContent className="[&_.text-subtle-foreground]:text-muted-foreground">
            <DropdownMenuRadioGroup onValueChange={picks.state} value={null}>
              <StateOptions current={null} vocab={vocab} />
            </DropdownMenuRadioGroup>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuGroup>
    </>
  );
}
