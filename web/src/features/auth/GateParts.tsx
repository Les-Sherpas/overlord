/**
 * The parts of the sign-in page's `Gate` card: its actions' looks, a failed sign-in's note, the screen-reader status of
 * a sign-in under way, and the button that waits on it.
 */

import type { AuthTrouble } from "@overlord/core/auth/trouble";
import { cn } from "cn";
import type { ReactNode } from "react";
import { Alert } from "@/components/ui/alert";
import { Button, buttonVariants } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { authText } from "./auth.i18n";

/** A full-width action whose label wraps rather than clips under large text on a narrow phone. */
export const ACTION =
  "h-auto min-h-8 whitespace-normal py-2 text-balance pointer-coarse:h-auto pointer-coarse:min-h-11";

/** A primary action drawn as a link (it navigates): the large primary button's look, wrapping like `ACTION`. */
export const ACTION_LINK = cn(buttonVariants({ size: "lg" }), ACTION);

/** A secondary action drawn as a link. */
export const SECONDARY_LINK = cn(buttonVariants({ size: "lg", variant: "outline" }), ACTION);

/**
 * A failed sign-in: what happened and what to do, with overlordd's own words folded away. The way forward (sign in
 * again) is the page's primary action, never a second link here.
 */
export function Trouble({ id, trouble }: { readonly id?: string; readonly trouble: AuthTrouble }) {
  return (
    <Alert className="flex-col items-start gap-1 text-sm" id={id} variant="destructive">
      <p className="text-pretty">{trouble.text}</p>
      {trouble.detail === null ? null : (
        <details className="w-full text-xs">
          <summary className="cursor-pointer py-1 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:flex pointer-coarse:min-h-11 pointer-coarse:items-center">
            {authText("details")}
          </summary>
          <p className="font-mono break-words text-muted-foreground">{trouble.detail}</p>
        </details>
      )}
    </Alert>
  );
}

/** What a screen reader hears about a sign-in step that is under way. */
export function Busy({ waiting }: { readonly waiting: boolean }) {
  return (
    <p aria-live="polite" className="sr-only">
      {waiting ? authText("signingInStatus") : ""}
    </p>
  );
}

/**
 * The form's one action. While its request is out it stays focusable (`aria-disabled`, not `disabled`), so focus is
 * still on it when the answer lands, and its "waiting" label keeps full contrast.
 */
export function WaitingButton({
  children,
  waiting,
}: {
  readonly children: ReactNode;
  readonly waiting: boolean;
}) {
  return (
    <Button
      aria-busy={waiting}
      className={cn(ACTION, "aria-busy:cursor-progress aria-disabled:not-aria-busy:opacity-50")}
      disabled={waiting}
      focusableWhenDisabled
      size="lg"
      type="submit"
    >
      {waiting ? <Spinner aria-hidden="true" /> : null}
      {children}
    </Button>
  );
}
