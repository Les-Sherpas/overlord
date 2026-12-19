import { cn } from "cn";
import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { Count } from "@/components/atoms/Count";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";

/** A tone's border, fill and text, held on hover and while the control's popup is open. */
const TONE = {
  danger:
    "border-destructive-border bg-destructive-soft text-destructive hover:border-destructive-border hover:bg-destructive-border/50 hover:text-destructive aria-expanded:bg-destructive-border/50 aria-expanded:text-destructive",
  info: "border-info-border bg-info-soft text-info hover:border-info-border hover:bg-info-border/50 hover:text-info aria-expanded:bg-info-border/50 aria-expanded:text-info",
  warn: "border-warn-border bg-warn-soft text-warn hover:border-warn-border hover:bg-warn-border/50 hover:text-warn aria-expanded:bg-warn-border/50 aria-expanded:text-warn",
} as const;

export type HeaderTone = keyof typeof TONE;

/**
 * The one icon button of a page header and its toolbar: a bordered box `--header-control-h` square (44px on touch), the
 * icon alone, quiet. With a `count` above zero it widens to hold the rolling number and takes the `tone`'s triplet
 * (warn by default); `active` marks a control whose state differs from the page's default, as an open popup does.
 * `label` is its accessible name and its tooltip text unless `tooltip` says it otherwise. A page's tool that shows its
 * label on a wide toolbar is a `HeaderToolButton`, the same box when folded; `headerButtonGuard.test.ts` keeps every
 * other header button out. As a base-ui trigger
 * (`<Popover.Trigger render={<HeaderIconButton … />} />`) it receives the trigger's props and ref.
 */
export function HeaderIconButton({
  icon,
  label,
  tooltip,
  count,
  tone = "warn",
  active = false,
  className,
  ...props
}: Omit<ComponentProps<typeof Button>, "children" | "size" | "variant" | "aria-label"> & {
  readonly icon: ReactNode;
  readonly label: string;
  readonly tooltip?: string;
  readonly count?: number | undefined;
  readonly tone?: HeaderTone | undefined;
  readonly active?: boolean;
}) {
  const counted = count !== undefined && count > 0;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <Button
            aria-label={label}
            className={cn(
              "shrink-0",
              counted ? TONE[tone] : "text-muted-foreground",
              active && !counted && "bg-muted text-foreground",
              className,
            )}
            data-tone={counted ? tone : undefined}
            size={counted ? "header" : "icon-header"}
            variant="outline"
            {...props}
          >
            {icon}
            {counted ? <Count value={count} /> : null}
          </Button>
        }
      />
      <TooltipContent side="bottom">{tooltip ?? label}</TooltipContent>
    </Tooltip>
  );
}
