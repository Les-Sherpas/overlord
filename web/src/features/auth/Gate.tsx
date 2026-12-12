/**
 * The frame and parts the two pre-session pages (`/login`, `/enroll`) share: the gate card, a failed step's note,
 * the screen-reader status of a passkey prompt, and the primary button that waits on it.
 */

import type { AuthTrouble } from "@overlord/core/auth/trouble";
import { cn } from "cn";
import { type ReactNode, useId, useLayoutEffect, useRef } from "react";
import { Alert } from "@/components/ui/alert";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Spinner } from "@/components/ui/spinner";
import { BrandMark, PRODUCT_NAME } from "@/features/shell/BrandZone";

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
 * Set by a gate that unmounts holding focus, for the gate that replaces it in the same commit: a card swap (checking
 * → form, form → saved) must not drop keyboard focus to the document.
 */
let handoff = false;

/**
 * A page shown before any session: the brand, the page's `h1`, its instructions at body size, then `children`, then
 * `footer` under them. The card hangs from a fixed offset rather than centring, so a message appearing below the
 * action never moves it. `focusHeading`: this card replaces another in place, so its heading takes focus and is
 * read out.
 */
export function Gate({
  children,
  description,
  focusHeading = false,
  footer,
  title,
}: {
  readonly children?: ReactNode;
  readonly description: ReactNode;
  readonly focusHeading?: boolean;
  readonly footer?: ReactNode;
  readonly title: string;
}) {
  const main = useRef<HTMLElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const focusOnMount = useRef(focusHeading);
  const descriptionId = useId();
  useLayoutEffect(() => {
    if (focusOnMount.current || handoff) {
      handoff = false;
      heading.current?.focus({ preventScroll: true });
    }
    const node = main.current;
    return () => {
      if (node?.contains(document.activeElement)) {
        handoff = true;
        // Only the card mounted in this same commit may take it.
        queueMicrotask(() => {
          handoff = false;
        });
      }
    };
  }, []);
  return (
    <main className="flex min-h-svh justify-center px-4 pt-[12svh] pb-6 sm:pt-[18svh]" ref={main}>
      <Card className="h-fit w-full max-w-sm">
        <CardHeader>
          <div className="mb-3 flex items-center gap-2 font-heading text-sm font-semibold text-muted-foreground">
            <BrandMark />
            {PRODUCT_NAME}
          </div>
          <CardTitle>
            <h1
              aria-describedby={descriptionId}
              className="text-xl font-semibold text-balance outline-none"
              ref={heading}
              tabIndex={-1}
            >
              {title}
            </h1>
          </CardTitle>
          <CardDescription className="text-sm text-pretty" id={descriptionId}>
            {description}
          </CardDescription>
        </CardHeader>
        <CardContent className="flex flex-col gap-3">
          {children}
          {footer === undefined ? null : (
            <div className="flex flex-col gap-1 text-xs text-pretty text-muted-foreground">
              {footer}
            </div>
          )}
        </CardContent>
      </Card>
    </main>
  );
}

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
