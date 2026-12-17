/**
 * The todo actions, defined once and drawn wherever todos are acted on: a row's `⋯` menu, the side panel and the
 * selection bar. Two groups, always in this order: Actions (Hand off to the main session, Postpone behind its windows) and Mark
 * as (Done in green, Cancelled in red, Stale, Noise), each entry with its icon, its label and an explanation shown a
 * second after it is hovered or focused. An entry that wouldn't change anything stays drawn, disabled, its explanation
 * saying why. What an entry does is the caller's (`Handlers`): one todo with its row, or a selection.
 */

import {
  actionWords,
  type Handlers,
  handOffLabel,
  handOffTip,
  MARKS,
  type MarkTone,
  postponeLabel,
  postponeTip,
  type Words,
  windowLabel,
} from "@overlord/core/inbox/actionTips";
import { type Closing, windows } from "@overlord/core/inbox/marks";
import { usePanel } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import {
  BanIcon,
  BellOffIcon,
  CheckIcon,
  ChevronDownIcon,
  ClockIcon,
  HourglassIcon,
  type LucideIcon,
  SendIcon,
} from "lucide-react";
import { type ReactElement, type ReactNode, useEffect, useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuSub,
  DropdownMenuSubContent,
  DropdownMenuSubTrigger,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { actionGroupsText } from "./actionGroups.i18n";

/** How long an entry is hovered or focused before its explanation shows: long enough to stay out of the way. */
const TIP_DELAY_MS = 1000;

/** The marks' icons, by the state they set. */
export const MARK_ICONS: Readonly<Record<Closing, LucideIcon>> = {
  cancelled: BanIcon,
  done: CheckIcon,
  noise: BellOffIcon,
  stale: HourglassIcon,
};

/** A button's colour for a mark's tone: the label and icon, never a fill. */
const TONE_TEXT: Readonly<Record<MarkTone, string>> = {
  default: "",
  destructive: "text-destructive hover:text-destructive",
  success: "text-ok hover:text-ok",
};

function useWords(count: number): Words {
  const { vocab } = usePanel();
  return actionWords(vocab, count);
}

/**
 * An entry with its explanation, beside it, `TIP_DELAY_MS` after it is hovered or focused. A menu highlights an entry
 * by focusing it and a tooltip opens at once on focus, so the delay is kept here, for both. `hidden` keeps it closed
 * (Postpone's, while its windows are open beside it).
 */
export function Tip({
  text,
  hidden = false,
  side = "left",
  children,
}: {
  readonly text: string;
  readonly hidden?: boolean;
  readonly side?: "left" | "top";
  readonly children: ReactElement;
}) {
  const [shown, show] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  return (
    <Tooltip
      onOpenChange={(open) => {
        clearTimeout(timer.current);
        if (open) timer.current = setTimeout(() => show(true), TIP_DELAY_MS);
        else show(false);
      }}
      open={shown && !hidden}
    >
      <TooltipTrigger delay={0} render={children} />
      <TooltipContent className="max-w-64" side={side}>
        {text}
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * An entry's label with, on a touch screen, what it does under it: the hover explanation (`Tip`) never reaches a finger.
 * With a mouse the line stays hidden. It repeats the explanation, so it stays out of the entry's name.
 */
function Described({ text, children }: { readonly text: string; readonly children: ReactNode }) {
  return (
    <span className="flex min-w-0 flex-col">
      <span>{children}</span>
      <span
        aria-hidden="true"
        className="hidden text-xs font-normal text-wrap text-muted-foreground pointer-coarse:block"
      >
        {text}
      </span>
    </span>
  );
}

/** The entries of a `⋯` menu: Actions (Hand off, Postpone ▸ windows), then Mark as. */
export function ActionMenuItems({ handlers }: { readonly handlers: Handlers }) {
  const { vocab } = usePanel();
  const words = useWords(handlers.count);
  // Postpone's explanation stands aside while its windows are open: both would sit at the menu's left.
  const [windowsOpen, setWindowsOpen] = useState(false);
  // An entry that doesn't apply stays listed, dimmed, its explanation saying why: hoverable, unlike the menu's default.
  const why = "data-disabled:pointer-events-auto";
  const { handOff } = handlers;
  return (
    <>
      <DropdownMenuGroup>
        <DropdownMenuLabel>{actionGroupsText("actions")}</DropdownMenuLabel>
        <Tip text={handOff.why ?? handOffTip(words)}>
          <DropdownMenuItem className={why} disabled={handOff.why !== null} onClick={handOff.run}>
            <SendIcon aria-hidden="true" />
            <Described text={handOff.why ?? handOffTip(words)}>{handOffLabel()}</Described>
          </DropdownMenuItem>
        </Tip>
        <DropdownMenuSub onOpenChange={setWindowsOpen}>
          <Tip hidden={windowsOpen} text={postponeTip(words)}>
            <DropdownMenuSubTrigger label={postponeLabel()}>
              <ClockIcon aria-hidden="true" />
              <Described text={postponeTip(words)}>{postponeLabel()}</Described>
            </DropdownMenuSubTrigger>
          </Tip>
          <DropdownMenuSubContent className="min-w-36">
            {windows().map((w) => {
              const no = handlers.postponeWhy(w);
              const item = (
                <DropdownMenuItem
                  className={why}
                  disabled={no !== null}
                  key={w.window}
                  onClick={() => handlers.postpone(w)}
                >
                  {windowLabel(w)}
                </DropdownMenuItem>
              );
              return no === null ? (
                item
              ) : (
                <Tip key={w.window} text={no}>
                  {item}
                </Tip>
              );
            })}
          </DropdownMenuSubContent>
        </DropdownMenuSub>
      </DropdownMenuGroup>
      <DropdownMenuSeparator />
      <DropdownMenuGroup>
        <DropdownMenuLabel>{actionGroupsText("markAs")}</DropdownMenuLabel>
        {MARKS.map(({ state, tone, tip }) => {
          const Icon = MARK_ICONS[state];
          const no = handlers.markWhy(state);
          const text = no ?? tip(words);
          return (
            <Tip key={state} text={text}>
              <DropdownMenuItem
                className={why}
                disabled={no !== null}
                onClick={() => handlers.mark(state)}
                variant={tone}
              >
                <Icon aria-hidden="true" />
                <Described text={text}>
                  {word(vocab, `menu.todo.${state}`, { sentence: true })}
                </Described>
              </DropdownMenuItem>
            </Tip>
          );
        })}
      </DropdownMenuGroup>
    </>
  );
}

/**
 * The two groups as labelled buttons, side by side with a rule between them where there is room (the side panel, the
 * selection bar). `stacked` puts the groups one under the other, where they would wrap (the side panel). `primary` draws
 * Hand off as the place's main action. `actions` and `marks` add the place's own buttons at the end of each group.
 */
export function ActionGroups({
  handlers,
  stacked = false,
  primary = false,
  actions,
  marks,
  menuSide = "bottom",
}: {
  readonly handlers: Handlers;
  readonly stacked?: boolean;
  readonly primary?: boolean;
  readonly actions?: ReactNode;
  readonly marks?: ReactNode;
  readonly menuSide?: "bottom" | "top";
}) {
  const { vocab } = usePanel();
  const words = useWords(handlers.count);
  const { handOff } = handlers;
  /** One entry's button; `why` disables it, keeping it focusable and hoverable for its explanation. */
  const entry = (args: {
    readonly key: string;
    readonly label: string;
    readonly Icon: LucideIcon;
    readonly tip: string;
    readonly why: string | null;
    readonly run: () => void;
    readonly className?: string;
    readonly main?: boolean;
  }) => (
    <Tip key={args.key} side="top" text={args.why ?? args.tip}>
      <Button
        className={cn("data-disabled:opacity-50", args.className)}
        disabled={args.why !== null}
        focusableWhenDisabled
        onClick={args.why === null ? args.run : undefined}
        size="sm"
        // i18n-ignore: button variants
        variant={args.main ? "default" : "outline"}
      >
        <args.Icon aria-hidden="true" data-icon="inline-start" />
        {args.label}
      </Button>
    </Tip>
  );
  return (
    <div
      className={
        stacked ? "flex flex-col items-start gap-2" : "flex flex-wrap items-center gap-1.5"
      }
    >
      <fieldset
        aria-label={actionGroupsText("actions")}
        className="flex min-w-0 flex-wrap items-center gap-1.5"
      >
        {entry({
          Icon: SendIcon,
          key: "hand-off",
          label: handOffLabel(),
          main: primary,
          run: handOff.run,
          tip: handOffTip(words),
          why: handOff.why,
        })}
        <PostponeMenu handlers={handlers} menuSide={menuSide} />
        {actions}
      </fieldset>
      {stacked ? null : <span aria-hidden="true" className="mx-0.5 h-5 w-px shrink-0 bg-border" />}
      <fieldset
        aria-label={actionGroupsText("markAs")}
        className="flex min-w-0 flex-wrap items-center gap-1.5"
      >
        {MARKS.map(({ state, tone, tip }) =>
          entry({
            className: TONE_TEXT[tone],
            Icon: MARK_ICONS[state],
            key: state,
            label: word(vocab, `menu.todo.${state}`, { sentence: true }),
            run: () => handlers.mark(state),
            tip: tip(words),
            why: handlers.markWhy(state),
          }),
        )}
        {marks}
      </fieldset>
    </div>
  );
}

/** Postpone as a button opening its windows (`For 1h`, …, `Forever`); `className` sizes it where the caller needs. */
function PostponeMenu({
  handlers,
  menuSide,
  className,
}: {
  readonly handlers: Handlers;
  readonly menuSide: "bottom" | "top";
  readonly className?: string | undefined;
}) {
  const words = useWords(handlers.count);
  return (
    <DropdownMenu>
      <Tip side="top" text={postponeTip(words)}>
        <DropdownMenuTrigger
          render={
            <Button className={className} size="sm" variant="outline">
              <ClockIcon aria-hidden="true" data-icon="inline-start" />
              {postponeLabel()}
              <ChevronDownIcon data-icon="inline-end" />
            </Button>
          }
        />
      </Tip>
      <DropdownMenuContent align="start" side={menuSide}>
        <DropdownMenuGroup>
          <DropdownMenuLabel>{postponeLabel()}</DropdownMenuLabel>
          {windows().map((w) => (
            <DropdownMenuItem
              disabled={handlers.postponeWhy(w) !== null}
              key={w.window}
              onClick={() => handlers.postpone(w)}
            >
              {windowLabel(w)}
            </DropdownMenuItem>
          ))}
        </DropdownMenuGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/**
 * What a phone leads with: Done as the primary button and Postpone beside it. In the panel they fill the row (`stretch`),
 * in the selection bar they keep their size. Everything else waits in `PhoneMore`.
 */
export function PrimaryPair({
  handlers,
  stretch = false,
}: {
  readonly handlers: Handlers;
  readonly stretch?: boolean;
}) {
  const { vocab } = usePanel();
  const why = handlers.markWhy("done");
  // The panel's pair fills its row; the selection bar's drops its icons, so Done, Postpone, More and Clear share one row.
  const grow = stretch ? "flex-1" : "max-md:[&>svg:first-child]:hidden";
  return (
    <>
      <Button
        className={cn("data-disabled:opacity-50", grow)}
        disabled={why !== null}
        focusableWhenDisabled
        onClick={why === null ? () => handlers.mark("done") : undefined}
        size="sm"
        variant="default"
      >
        <CheckIcon aria-hidden="true" data-icon="inline-start" />
        {word(vocab, "menu.todo.done", { sentence: true })}
      </Button>
      <PostponeMenu className={grow} handlers={handlers} menuSide="top" />
    </>
  );
}

/** One entry of a phone's More menu: its icon and label, and under them what it does, in words a finger can read. */
function MoreEntry({
  Icon,
  label,
  text,
  why,
  tone,
  run,
}: {
  readonly Icon: LucideIcon;
  readonly label: string;
  readonly text: string;
  readonly why: string | null;
  readonly tone: MarkTone;
  readonly run: () => void;
}) {
  const textId = useId();
  return (
    <DropdownMenuItem
      aria-describedby={textId}
      className="items-start"
      disabled={why !== null}
      onClick={run}
      variant={tone}
    >
      <Icon aria-hidden="true" className="mt-0.5" />
      <span className="flex min-w-0 flex-col">
        <span>{label}</span>
        <span
          aria-hidden="true"
          className="text-xs font-normal text-wrap text-muted-foreground"
          id={textId}
        >
          {why ?? text}
        </span>
      </span>
    </DropdownMenuItem>
  );
}

/**
 * A phone's More menu, a sheet: Hand off (`handOff`) when the place has no button for it, then Cancelled, Stale and
 * Noise (Done is the primary button), each saying what it does; `marks` add entries to the Mark as group (the panel's
 * triage states), `children` follow it (the selection bar's Priority and State).
 */
export function PhoneMore({
  handlers,
  handOff = false,
  marks,
  children,
}: {
  readonly handlers: Handlers;
  readonly handOff?: boolean;
  readonly marks?: ReactNode;
  readonly children?: ReactNode;
}) {
  const { vocab } = usePanel();
  const words = useWords(handlers.count);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button size="sm" variant="outline">
            {actionGroupsText("more")}
            <ChevronDownIcon data-icon="inline-end" />
          </Button>
        }
      />
      <DropdownMenuContent align="end" side="top">
        {handOff ? (
          <DropdownMenuGroup>
            <DropdownMenuLabel>{actionGroupsText("actions")}</DropdownMenuLabel>
            <MoreEntry
              Icon={SendIcon}
              label={handOffLabel()}
              run={handlers.handOff.run}
              text={handOffTip(words)}
              tone="default"
              why={handlers.handOff.why}
            />
          </DropdownMenuGroup>
        ) : null}
        <DropdownMenuGroup>
          <DropdownMenuLabel>{actionGroupsText("markAs")}</DropdownMenuLabel>
          {MARKS.filter(({ state }) => state !== "done").map(({ state, tone, tip }) => (
            <MoreEntry
              Icon={MARK_ICONS[state]}
              key={state}
              label={word(vocab, `menu.todo.${state}`, { sentence: true })}
              run={() => handlers.mark(state)}
              text={tip(words)}
              tone={tone}
              why={handlers.markWhy(state)}
            />
          ))}
          {marks}
        </DropdownMenuGroup>
        {children}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
