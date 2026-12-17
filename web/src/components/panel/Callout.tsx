/**
 * The only place a setting's text takes a tone: a bordered box with a title. Everything else in settings is neutral
 * text, and text that states the obvious is left out.
 *
 * The bar: a callout is for a change that loses data, cannot be undone or stops a feature in a way the field does not
 * make obvious (`note`, neutral ink: a row's `warning`), or for a fault to fix now: a refused write, a service that
 * does not answer, a key that opens nothing (`fault`, the danger tone). Never yellow.
 */

import { cn } from "cn";
import { InfoIcon, OctagonXIcon, X } from "lucide-react";
import type { ReactNode } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";

export function Callout({
  tone,
  title,
  children,
  id,
  onDismiss,
  className,
}: {
  readonly tone: "note" | "fault";
  readonly title: string;
  readonly children: ReactNode;
  readonly id?: string;
  /** A fault the owner can put away: an X in the corner, its accessible name `label`. */
  readonly onDismiss?: { readonly label: string; readonly dismiss: () => void };
  readonly className?: string;
}) {
  const Icon = tone === "fault" ? OctagonXIcon : InfoIcon;
  return (
    <Alert
      className={cn(
        "max-w-[32rem] flex-col items-start gap-0.5 text-(length:--text-sm)",
        onDismiss && "pr-10",
        className,
      )}
      data-callout={tone}
      id={id}
      // A standing note is read with the row; only a fault interrupts.
      // i18n-ignore: an ARIA role
      role={tone === "fault" ? "alert" : "note"}
      // i18n-ignore: a variant name
      variant={tone === "fault" ? "destructive" : "default"}
    >
      <AlertTitle className="flex items-center gap-1.5">
        <Icon
          aria-hidden="true"
          className={cn("size-3.5 shrink-0", tone === "note" && "text-muted-foreground")}
        />
        {title}
      </AlertTitle>
      <AlertDescription className="text-pretty text-(length:--text-sm) [overflow-wrap:break-word] [&_p:not(:last-child)]:mb-1">
        {children}
      </AlertDescription>
      {onDismiss === undefined ? null : (
        <Button
          aria-label={onDismiss.label}
          className="absolute top-1 right-1"
          onClick={onDismiss.dismiss}
          size="icon-sm"
          variant="ghost"
        >
          <X />
        </Button>
      )}
    </Alert>
  );
}
