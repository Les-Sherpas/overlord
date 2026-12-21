import type { Todo } from "@overlord/api/client/types.gen";
import type { Closing, OpenMark } from "@overlord/core/inbox/marks";
import { levelOf, stateOf } from "@overlord/core/inbox/pickers";
import { usePanel } from "@overlord/core/panel/context";
import {
  ChartNoAxesColumnIncreasingIcon,
  ChevronDownIcon,
  CircleDotIcon,
  type LucideIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { LevelOptions, StateOptions } from "./PickerMenu";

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
          <Button size="dense" variant="outline">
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
    <fieldset aria-label="Set" className="flex min-w-0 flex-wrap items-center gap-1.5">
      <BulkMenu
        Icon={ChartNoAxesColumnIncreasingIcon}
        label="Priority"
        menuSide={menuSide}
        onPick={picks.level}
      >
        <LevelOptions />
      </BulkMenu>
      <BulkMenu Icon={CircleDotIcon} label="State" menuSide={menuSide} onPick={picks.state}>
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
        <DropdownMenuLabel>Set for all</DropdownMenuLabel>
        <DropdownMenuSub>
          <DropdownMenuSubTrigger>
            <ChartNoAxesColumnIncreasingIcon aria-hidden="true" />
            Priority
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
            State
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
