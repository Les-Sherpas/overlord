import {
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
} from "@overlord/core/tokens/motion";
import { AnimatePresence, m, useIsPresent } from "motion/react";
import type { ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { Count } from "@/components/atoms/Count";

/** What the floating selection bar says and offers while rows are checked. */
export type SelectionBarState = {
  /** How many rows are checked on screen. */
  readonly chosen: number;
  /** Every row the server's view matches is chosen, past the ones on screen. */
  readonly everything: boolean;
  /** Every row the list holds, on every page. */
  readonly all: number;
  /** A phone's Select all, while not every row on screen is checked: how many there are. */
  readonly selectAll: number | null;
  /** The view matches more rows than the page holds: offer them all, or back to the page's. */
  readonly more: boolean;
  readonly noun: (count: number) => string;
  readonly pickAll: () => void;
  readonly toggleEverything: () => void;
  readonly clear: () => void;
};

/**
 * The floating bar over a table while rows are checked: the count, Select all on a phone, every row the view matches,
 * the page's `actions` and Clear. It rises 6 px as it fades in, and fades out faster; leaving, it keeps the count it last
 * showed. Nothing is drawn while `state` is null.
 */
export function SelectionBar({
  state,
  actions,
  measure,
}: {
  readonly state: SelectionBarState | null;
  readonly actions: ReactNode;
  /** Reports the bar's height: a page keeps that much room under its last part, so the bar covers no row. */
  readonly measure: (el: HTMLElement | null) => (() => void) | undefined;
}) {
  return (
    <AnimatePresence>
      {state === null ? null : (
        <div
          className="pointer-events-none fixed inset-x-0 bottom-4 z-chrome flex justify-center px-4 max-md:bottom-[calc(4.5rem+env(safe-area-inset-bottom))] md:left-(--sidebar-width)"
          key="selection"
        >
          <SelectionControls measure={measure}>
            <span className="px-1 text-sm font-medium tabular-nums">
              {state.everything ? (
                <>
                  All <Count value={state.all} />
                </>
              ) : (
                <Count value={state.chosen} />
              )}{" "}
              selected
            </span>
            {state.selectAll === null ? null : (
              <Button onClick={state.pickAll} size="dense" variant="link">
                Select all {state.selectAll}
              </Button>
            )}
            {state.more ? (
              <Button onClick={state.toggleEverything} size="dense" variant="link">
                {state.everything
                  ? `Only this page's ${state.chosen}`
                  : `Select all ${state.all} ${state.noun(state.all)}`}
              </Button>
            ) : null}
            {actions}
            <Button onClick={state.clear} size="dense" variant="ghost">
              Clear
            </Button>
          </SelectionControls>
        </div>
      )}
    </AnimatePresence>
  );
}

/** The bar can finish fading out, but its stale controls cannot be focused or used. */
function SelectionControls({
  children,
  measure,
}: {
  readonly children: ReactNode;
  readonly measure: (el: HTMLElement | null) => (() => void) | undefined;
}) {
  const present = useIsPresent();
  return (
    <m.div
      animate={{ opacity: 1, y: 0 }}
      aria-hidden={present ? undefined : true}
      aria-label="Selection"
      className="pointer-events-auto flex flex-wrap items-center gap-2 rounded-xl border bg-popover px-3 py-2 shadow-lg"
      exit={{
        opacity: 0,
        y: 6,
        transition: { duration: MOTION_FAST_S, ease: MOTION_EASE_MOVE },
      }}
      inert={!present}
      initial={{ opacity: 0, y: 6 }}
      ref={measure}
      role="toolbar"
      transition={{ duration: MOTION_DURATION_S, ease: MOTION_EASE }}
    >
      {children}
    </m.div>
  );
}
