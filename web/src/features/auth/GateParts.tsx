/**
 * The parts the two pre-session pages (`/login`, `/enroll`) share inside their `Gate` card: a failed step's note,
 * the screen-reader status of a passkey prompt, and the primary button that waits on it.
 */

import type { AuthTrouble } from "@overlord/core/auth/trouble";
import { cn } from "cn";
import type { ReactNode } from "react";
import { Alert } from "@/components/ui/alert";
import { Button, buttonVariants } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";

/** A full-width action whose label wraps rather than clips under large text on a narrow phone. */
const ACTION =
  "h-auto min-h-8 whitespace-normal py-2 text-balance pointer-coarse:h-auto pointer-coarse:min-h-11";

/** A primary action drawn as a link (it navigates): the large primary button's look, wrapping like `ACTION`. */
export const ACTION_LINK = cn(buttonVariants({ size: "lg" }), ACTION);

/** A secondary action drawn as a link. */
export const SECONDARY_LINK = cn(buttonVariants({ size: "lg", variant: "outline" }), ACTION);

/**
 * A link inside a sentence: underlined, its tap area grown on touch without moving the line, its focus drawn in the
 * ring colour, and never broken across lines.
 */
export const INLINE_LINK =
  "whitespace-nowrap py-1 font-medium text-foreground underline underline-offset-3 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:py-3";

/**
 * A failed passkey step: what happened and what to do, with overlordd's own words folded away. The way forward (sign
 * in, try again) is the page's primary action, never a second link here.
 */
export function Trouble({ id, trouble }: { readonly id?: string; readonly trouble: AuthTrouble }) {
  return (
    <Alert className="flex-col items-start gap-1 text-sm" id={id} variant="destructive">
      <p className="text-pretty">{trouble.text}</p>
      {trouble.detail === null ? null : (
        <details className="w-full text-xs">
          <summary className="cursor-pointer py-1 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:flex pointer-coarse:min-h-11 pointer-coarse:items-center">
            Details
          </summary>
          <p className="font-mono break-words text-muted-foreground">{trouble.detail}</p>
        </details>
      )}
    </Alert>
  );
}

/** What a screen reader hears about the browser's passkey prompt. */
export function Busy({
  cancelled,
  waiting,
}: {
  readonly cancelled: boolean;
  readonly waiting: boolean;
}) {
  return (
    <p aria-live="polite" className="sr-only">
      {waiting ? "Waiting for your passkey." : cancelled ? "Cancelled." : ""}
    </p>
  );
}

/**
 * The page's one action. While the passkey prompt is up it stays focusable (`aria-disabled`, not `disabled`), so
 * focus is still on it when the prompt closes, and its "waiting" label keeps full contrast. `cooling`: overlordd asked
 * for a pause; the button rests until it passes.
 */
export function PasskeyButton({
  children,
  cooling = false,
  onClick,
  type = "button",
  waiting,
}: {
  readonly children: ReactNode;
  readonly cooling?: boolean;
  readonly onClick?: () => void;
  readonly type?: "button" | "submit";
  readonly waiting: boolean;
}) {
  return (
    <Button
      aria-busy={waiting}
      className={cn(ACTION, "aria-busy:cursor-progress aria-disabled:not-aria-busy:opacity-50")}
      disabled={waiting || cooling}
      focusableWhenDisabled
      onClick={onClick}
      size="lg"
      type={type}
    >
      {waiting ? <Spinner aria-hidden="true" /> : null}
      {waiting ? "Waiting for your passkey…" : cooling ? "Try again in a moment" : children}
    </Button>
  );
}

/** Abandons the passkey prompt the page is waiting on. */
export function CancelButton({ onClick }: { readonly onClick: () => void }) {
  return (
    <Button className={ACTION} onClick={onClick} size="lg" variant="ghost">
      Cancel
    </Button>
  );
}
