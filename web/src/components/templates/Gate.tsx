import { type ReactNode, useId, useLayoutEffect, useRef } from "react";
import { BrandMark, PRODUCT_NAME } from "@/components/atoms/BrandMark";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/atoms/Card";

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
    <main
      className="flex min-h-svh justify-center px-4 pt-gate-top pb-6 sm:pt-gate-top-sm"
      ref={main}
    >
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
