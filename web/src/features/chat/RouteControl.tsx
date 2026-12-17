import {
  DEFAULT_DELIVERY,
  type Delivery,
  deliverySaid,
  deliveryWord,
} from "@overlord/core/chat/delivery";
import { cn } from "cn";
import { ChevronDownIcon, ClockIcon, CornerDownRightIcon, SquareIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { composerText } from "./composer.i18n";

/** A destination's glyph, in the order the bar draws them. */
const SEGMENTS = [
  { icon: CornerDownRightIcon, value: "steer" },
  { icon: ClockIcon, value: "queue" },
  { icon: SquareIcon, value: "stop" },
] as const;

const SEGMENT =
  "h-6 min-w-6.5 gap-1 px-1.5 text-xs font-medium pointer-coarse:h-11 pointer-coarse:px-2.5";

/**
 * The routing control, one radio group: where the next message goes while a turn runs — Steer (into the turn at its next
 * step), Queue (after it ends), or Stop & send (stop it and start the next with the message). Glyphs only, at every
 * width: the action beside it is the one control that names the destination, so a word here would say it twice. Each
 * glyph's name and sentence are its accessible name and tooltip. The checked one sits on the card (Stop & send on the
 * danger triplet); arrow keys move the choice. Idle it draws nothing: a new turn is the only destination, and the line under the bar says so.
 */
export function RouteControl({
  busy,
  disabled,
  onChange,
  value,
}: {
  readonly busy: boolean;
  /** Nothing can be sent (the session is not ready): the row dims and its segments take no press. */
  readonly disabled: boolean;
  readonly onChange: (value: Delivery) => void;
  /** The checked destination; null while idle. */
  readonly value: Delivery | null;
}) {
  // Idle there is one destination, a new turn, which the line under the bar and the Send button already say.
  if (!busy) {
    return null;
  }
  const ariaDisabled = disabled ? "true" : undefined;
  return (
    <div
      aria-disabled={ariaDisabled}
      aria-label={composerText("whereGoes")}
      className="inline-flex shrink-0 items-center gap-px rounded-md border border-border bg-muted p-0.5 @max-[495px]:p-px"
      onKeyDown={(event) => {
        if (disabled) {
          return;
        }
        const here = SEGMENTS.findIndex((segment) => segment.value === (value ?? DEFAULT_DELIVERY));
        const to =
          event.key === "ArrowRight" || event.key === "ArrowDown"
            ? (here + 1) % SEGMENTS.length
            : event.key === "ArrowLeft" || event.key === "ArrowUp"
              ? (here - 1 + SEGMENTS.length) % SEGMENTS.length
              : event.key === "Home"
                ? 0
                : event.key === "End"
                  ? SEGMENTS.length - 1
                  : -1;
        const next = SEGMENTS[to];
        if (next === undefined) {
          return;
        }
        event.preventDefault();
        // The checked segment is the one that takes the focus, as in a native radio group; choosing is only a choice,
        // never a stop: Stop & send acts through the action.
        onChange(next.value);
        event.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]')[to]?.focus();
      }}
      role="radiogroup"
    >
      {SEGMENTS.map(({ icon: Icon, value: destination }) => {
        const checked = (value ?? DEFAULT_DELIVERY) === destination;
        const danger = destination === "stop";
        const name = `${deliveryWord(destination)}: ${deliverySaid(destination)}`;
        return (
          <Button
            aria-checked={checked}
            aria-label={name}
            className={cn(
              SEGMENT,
              checked
                ? danger
                  ? "bg-destructive-soft text-destructive ring-1 ring-destructive-border ring-inset hover:bg-destructive-soft"
                  : "bg-card text-foreground shadow-xs ring-1 ring-foreground/8 ring-inset hover:bg-card"
                : "text-muted-foreground hover:bg-transparent hover:text-foreground",
            )}
            disabled={disabled}
            key={destination}
            onClick={() => onChange(destination)}
            role="radio"
            size="xs"
            tabIndex={checked ? 0 : -1}
            title={`${deliveryWord(destination)} · ${deliverySaid(destination)}`}
            variant="ghost"
          >
            <Icon aria-hidden="true" />
          </Button>
        );
      })}
    </div>
  );
}

/**
 * The same choice on a phone, where three bare glyphs at a finger's size would crowd out the model and say nothing
 * without a hover: one 44px chooser naming the checked destination in a word ("Queue ▾", Stop & send on the danger
 * triplet), opening a sheet of the three with their sentences. Send beside it then needs only its arrow.
 */
export function RouteChooser({
  busy,
  disabled,
  onChange,
  value,
}: {
  readonly busy: boolean;
  readonly disabled: boolean;
  readonly onChange: (value: Delivery) => void;
  readonly value: Delivery | null;
}) {
  if (!busy) {
    return null;
  }
  const checked = value ?? DEFAULT_DELIVERY;
  const Icon = SEGMENTS.find((segment) => segment.value === checked)?.icon ?? CornerDownRightIcon;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger
        render={
          <Button
            aria-label={composerText("whereGoesNow", { word: deliveryWord(checked) })}
            className={cn(
              "shrink-0 gap-1 font-medium shadow-none ring-1 ring-inset",
              checked === "stop"
                ? "bg-destructive-soft text-destructive ring-destructive-border hover:bg-destructive-soft"
                : "bg-muted text-foreground ring-border-faint hover:bg-surface-3",
            )}
            disabled={disabled}
            size="compact"
            variant="ghost"
          />
        }
      >
        <Icon aria-hidden="true" />
        {deliveryWord(checked)}
        {/* Under 430px the chevron goes, as the model chip's does: its room is the model's name. */}
        <ChevronDownIcon
          aria-hidden="true"
          className="size-3 text-muted-foreground @max-[495px]:hidden"
        />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-72 rounded-md p-1" side="top">
        <DropdownMenuRadioGroup onValueChange={(next: Delivery) => onChange(next)} value={checked}>
          <DropdownMenuLabel className="px-2 pt-1.5 pb-1 text-(length:--text-2xs) font-semibold tracking-[0.025em] uppercase">
            {composerText("whereGoes")}
          </DropdownMenuLabel>
          {SEGMENTS.map(({ icon: SegmentIcon, value: destination }) => (
            <DropdownMenuRadioItem
              className={cn("items-start gap-2", destination === "stop" && "text-destructive")}
              closeOnClick
              key={destination}
              value={destination}
            >
              <SegmentIcon aria-hidden="true" className="mt-0.5" />
              <span className="flex flex-col">
                <span className="font-medium">{deliveryWord(destination)}</span>
                <span className="text-xs text-muted-foreground">{deliverySaid(destination)}</span>
              </span>
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
