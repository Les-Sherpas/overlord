"use client";

import {
  cubic,
  LAYOUT_SPRING,
  MOTION_DURATION_MS,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_MS,
  MOTION_SLOW_MS,
} from "@overlord/core/tokens/motion";
import { AnimatePresence, LayoutGroupContext, m, PresenceContext, usePresence } from "motion/react";
import {
  Children,
  type ComponentPropsWithoutRef,
  type ComponentPropsWithRef,
  createContext,
  createElement,
  type ElementType,
  isValidElement,
  type RefObject,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useReducedMotion } from "@/lib/motion";

/** How long a restored row holds its accent tint, fading back to its own fill. */
const TINT_MS = 1200;

/** How long a key stays marked when nothing comes of it (a refusal that keeps the row, an Undo that never lands). */
const MARK_MS = 15_000;

/** How long after a row starts leaving its list ignores pointer clicks: a double click's second half (the OS default interval). */
const CLICK_GUARD_MS = 500;

/** Where focus may sit while it still belongs to a row: a menu, a list or a dialog the row opened. */
const POPUP = '[role="menu"],[role="listbox"],[role="dialog"],[role="alertdialog"]';
const MODAL = '[data-slot="dialog-content"],[data-slot="alert-dialog-content"]';

/** What a keyboard reaches in a row, in order. */
const FOCUSABLE =
  'a[href]:not([tabindex="-1"]),button:not([disabled]):not([tabindex="-1"]),input:not([disabled]):not([tabindex="-1"]),[tabindex]:not([tabindex="-1"])';

type Marks = { readonly leaving: ReadonlySet<string>; readonly restored: ReadonlySet<string> };

/**
 * Which of a list's rows move when they go and come back. A list given one animates only the rows marked here: `leave`
 * before a row goes (Done, a bulk action), `restore` before it comes back (Undo, a refusal). Every other change (a
 * filter, a sort, a page, a refetch) redraws at once. A mark lapses once its row has moved, or after `MARK_MS`.
 */
export type ListMotion = Marks & {
  readonly leave: (key: string) => void;
  readonly restore: (key: string) => void;
  readonly settle: (key: string) => void;
};

/** Marks that mark nothing: a list given this moves no row, whatever changes in it. */
export const NO_MOTION: ListMotion = {
  leave: () => undefined,
  leaving: new Set(),
  restore: () => undefined,
  restored: new Set(),
  settle: () => undefined,
};

/** A list's marks, kept by whatever outlives its rows (the page, not the list), so an Undo after the last row still lands. */
export function useListMotion(): ListMotion {
  const [marks, setMarks] = useState<Marks>({ leaving: new Set(), restored: new Set() });
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());
  useEffect(() => {
    const pending = timers.current;
    return () => {
      for (const t of pending.values()) {
        clearTimeout(t);
      }
    };
  }, []);
  const settle = useCallback((key: string) => {
    clearTimeout(timers.current.get(key));
    timers.current.delete(key);
    setMarks((was) =>
      was.leaving.has(key) || was.restored.has(key)
        ? { leaving: without(was.leaving, key), restored: without(was.restored, key) }
        : was,
    );
  }, []);
  const mark = useCallback(
    (key: string, as: keyof Marks) => {
      clearTimeout(timers.current.get(key));
      timers.current.set(
        key,
        setTimeout(() => settle(key), MARK_MS),
      );
      setMarks((was) =>
        as === "leaving"
          ? { leaving: new Set(was.leaving).add(key), restored: without(was.restored, key) }
          : { leaving: without(was.leaving, key), restored: new Set(was.restored).add(key) },
      );
    },
    [settle],
  );
  const leave = useCallback((key: string) => mark(key, "leaving"), [mark]);
  const restore = useCallback((key: string) => mark(key, "restored"), [mark]);
  return useMemo(() => ({ ...marks, leave, restore, settle }), [marks, leave, restore, settle]);
}

function without(set: ReadonlySet<string>, key: string): ReadonlySet<string> {
  if (!set.has(key)) {
    return set;
  }
  const next = new Set(set);
  next.delete(key);
  return next;
}

type ListContextValue = {
  /** Null: every row that goes fades out, and none comes back tinted. */
  readonly motion: ListMotion | null;
  /** Rows that join after the list's first draw open their gap and fade in (a live list's new entry). */
  readonly arrivals: boolean;
  /** Changes in the commit a row that faded leaves or a restored row arrives: the rows measure themselves then, and only then. */
  readonly version: string;
  /** Set by a row that fades out, read when the exits complete: a row dropped with no fade (a filter) moves nothing. */
  readonly faded: { current: boolean };
};

const ListContext = createContext<ListContextValue>({
  arrivals: false,
  faded: { current: false },
  motion: null,
  version: "",
});

/** The marks of the list a row sits in, for a control in the row that removes it (a pin's check). */
export function useAnimatedList(): ListMotion | null {
  return useContext(ListContext).motion;
}

type ListTag = "ul" | "ol" | "tbody" | "div";

/**
 * A list whose rows leave and come back in place: a row that goes fades out (`--motion-fast`, `--ease-move`) while the
 * rows after it close up (a list item shrinks over `--motion-duration`, a table row is passed by the layout spring); a
 * restored row opens its gap, fades in and holds an accent tint for 1.2s.
 * Its children are `AnimatedItem`s keyed by their `itemKey`. Without `motion` every row that goes fades out (a short
 * list with no filter); with it, only the rows it marks move. With `arrivals`, a row that joins after the list's first
 * draw opens its gap and fades in, untinted (a live list's new entry); key the list afresh when its rows change for
 * another reason (a filter), so they redraw at once. Reduced motion keeps the fades and the tint, and the rows snap.
 * Never inside the streaming transcript.
 */
export function AnimatedList<T extends ListTag>({
  as,
  motion,
  arrivals = false,
  children,
  ...rest
}: ComponentPropsWithRef<T> & {
  readonly as: T;
  readonly motion?: ListMotion;
  readonly arrivals?: boolean;
}) {
  const [left, setLeft] = useState(0);
  const faded = useRef(false);
  // AnimatePresence calls it in the commit that drops the rows that faded out, so the others measure before they move.
  const group = useMemo(
    () => ({
      forceRender: () => {
        if (faded.current) {
          faded.current = false;
          setLeft((n) => n + 1);
        }
      },
    }),
    [],
  );
  const arrived: string[] = [];
  if (motion !== undefined && motion.restored.size > 0) {
    Children.forEach(children, (child) => {
      if (
        isValidElement(child) &&
        typeof child.key === "string" &&
        motion.restored.has(child.key)
      ) {
        arrived.push(child.key);
      }
    });
  }
  const version = `${left}:${arrived.join(",")}`;
  const value = useMemo(
    () => ({ arrivals, faded, motion: motion ?? null, version }),
    [arrivals, motion, version],
  );
  return createElement(
    as,
    rest,
    <ListContext value={value}>
      <LayoutGroupContext value={group}>
        <AnimatePresence initial={false}>{children}</AnimatePresence>
      </LayoutGroupContext>
    </ListContext>,
  );
}

type ItemTag = "li" | "tr" | "div";

/** The row of the same kind after `node` in its list, else the one before: where focus goes when `node` leaves. */
function neighbour(node: HTMLElement): HTMLElement | null {
  const kind = node.getAttribute("data-animated-item");
  const rows = [...(node.parentElement?.children ?? [])].filter(
    (el): el is HTMLElement =>
      el instanceof HTMLElement &&
      el.getAttribute("data-animated-item") === kind &&
      (el === node || !el.hasAttribute("data-exiting")),
  );
  const at = rows.indexOf(node);
  return rows[at + 1] ?? rows[at - 1] ?? null;
}

/** In `to`, the control in the place `from` held in `row` (the same column's button), else `to` itself if it takes focus. */
function sameSlot(row: HTMLElement, from: Element, to: HTMLElement): HTMLElement | null {
  const slot = [...row.querySelectorAll(FOCUSABLE)].indexOf(from);
  const there = [...to.querySelectorAll<HTMLElement>(FOCUSABLE)];
  return (
    there[Math.min(Math.max(slot, 0), there.length - 1)] ??
    (to.hasAttribute("tabindex") ? to : null)
  );
}

/**
 * Whether focus still belongs to `row`: in it, in a menu it opened, or dropped to the page as such a menu closed. An open
 * modal (the app's dialogs) is never a row's own popup: a row leaving under one, as an ask's row does while its dialog
 * steps to the next ask, leaves focus where the dialog put it.
 */
function focusWith(row: HTMLElement): boolean {
  const active = document.activeElement;
  if (active === null || active === document.body || row.contains(active)) {
    return true;
  }
  return active.closest(MODAL) === null && active.closest(POPUP) !== null;
}

/** The box properties a row closes to nothing, so the rows below it flow up as it shrinks. */
const BOX = [
  "paddingTop",
  "paddingBottom",
  "marginTop",
  "marginBottom",
  "borderTopWidth",
  "borderBottomWidth",
] as const;

/** `el`'s box now and closed to nothing, as Web Animations keyframes. */
function boxFrames(el: HTMLElement): readonly [Keyframe, Keyframe] {
  const style = getComputedStyle(el);
  const open: Keyframe = { height: `${el.getBoundingClientRect().height}px`, overflow: "hidden" };
  const shut: Keyframe = { height: "0px", overflow: "hidden" };
  for (const prop of BOX) {
    open[prop] = style[prop];
    shut[prop] = "0px";
  }
  return [open, shut];
}

/**
 * Swallows pointer clicks on `list` for `CLICK_GUARD_MS`: the rest of a quick double click on a row's check, which would
 * otherwise land on the row that moved up under the pointer (on the Brief, quick clicks closed the next pin). Keyboard
 * activation (`detail` 0) passes.
 */
function guardClicks(list: Element | null): void {
  if (list === null) {
    return;
  }
  const swallow = (event: Event) => {
    if (event instanceof MouseEvent && event.detail > 0) {
      event.preventDefault();
      event.stopPropagation();
    }
  };
  list.addEventListener("click", swallow, { capture: true });
  setTimeout(() => list.removeEventListener("click", swallow, { capture: true }), CLICK_GUARD_MS);
}

/** Whether a row of this tag closes by shrinking (a list item) or is moved aside by `layout` (a table row). */
const flows = (tag: ItemTag): boolean => tag !== "tr";

/** The control a keyboard last used in `node`, while focus has not left for somewhere of its own. */
function useLastFocused(node: RefObject<HTMLElement | null>): RefObject<Element | null> {
  const last = useRef<Element | null>(null);
  useEffect(() => {
    const el = node.current;
    if (el === null) {
      return;
    }
    const onIn = (event: FocusEvent) => {
      last.current = event.target instanceof Element ? event.target : null;
    };
    const onOut = (event: FocusEvent) => {
      const to = event.relatedTarget;
      if (to instanceof Element && !el.contains(to) && to.closest(POPUP) === null) {
        last.current = null;
      }
    };
    el.addEventListener("focusin", onIn);
    el.addEventListener("focusout", onOut);
    return () => {
      el.removeEventListener("focusin", onIn);
      el.removeEventListener("focusout", onOut);
    };
  }, [node]);
  return last;
}

/**
 * Draws `el`'s background from the accent back to its own over 1.2s: the row a reader comes back to, or one restored.
 * A colour, so it stays for a reader who asked for less motion.
 */
export function tintRow(el: HTMLElement): void {
  if (typeof el.animate !== "function") {
    return;
  }
  el.animate(
    [
      { backgroundColor: "var(--accent)" },
      { backgroundColor: getComputedStyle(el).backgroundColor },
    ],
    { duration: TINT_MS, easing: cubic(MOTION_EASE) },
  );
}

/** How a row enters: restored (opens, fades in, tinted), arrived (opens, fades in) or already there. */
type Entrance = "restored" | "arrived" | null;

/** A restored or arrived row opens its gap and fades in, once, as it mounts; a restored one also holds a tint. */
function useEnterAnimation(
  node: RefObject<HTMLElement | null>,
  {
    as,
    itemKey,
    motion,
    entrance,
    still,
  }: {
    readonly as: ItemTag;
    readonly itemKey: string;
    readonly motion: ListMotion | null;
    readonly entrance: Entrance;
    readonly still: boolean;
  },
): void {
  useLayoutEffect(() => {
    const el = node.current;
    if (entrance === null || el === null || typeof el.animate !== "function") {
      return;
    }
    if (flows(as) && !still) {
      const [open, shut] = boxFrames(el);
      el.animate([shut, open], {
        duration: MOTION_SLOW_MS,
        easing: cubic(MOTION_EASE_MOVE),
      });
    }
    el.animate([{ opacity: 0 }, { opacity: 1 }], {
      duration: MOTION_DURATION_MS,
      easing: cubic(MOTION_EASE),
    });
    if (entrance === "arrived") {
      return;
    }
    tintRow(el);
    const done = setTimeout(() => motion?.settle(itemKey), TINT_MS);
    return () => clearTimeout(done);
    // Once, as it arrives: a later mark is another row's business.
  }, []);
}

/** A row that goes fades out (a list item also shrinks), hands keyboard focus on and ends its presence when done. */
function useExitAnimation(
  node: RefObject<HTMLElement | null>,
  {
    as,
    faded,
    itemKey,
    last,
    motion,
    present,
    safeToRemove,
    still,
  }: {
    readonly as: ItemTag;
    readonly faded: RefObject<boolean>;
    readonly itemKey: string;
    readonly last: RefObject<Element | null>;
    readonly motion: ListMotion | null;
    readonly present: boolean;
    readonly safeToRemove: (() => void) | null | undefined;
    readonly still: boolean;
  },
): void {
  // `motion` and the key as of this exit; a change while it fades does not restart it.
  // After the list's own layout effects: AnimatePresence must have marked the row as leaving before it is done.
  const fades = motion === null || motion.leaving.has(itemKey);
  useEffect(() => {
    const el = node.current;
    if (present || el === null) {
      return;
    }
    const was = last.current;
    el.inert = true;
    el.setAttribute("data-exiting", "");
    const next = was === null ? null : neighbour(el);
    const target = was !== null && next !== null ? sameSlot(el, was, next) : null;
    // Focus in an open modal waits there: the hand-on below runs once the row is gone, if the modal let focus go.
    if (focusWith(el)) {
      target?.focus();
    }
    const running: Animation[] = [];
    let gone = false;
    const remove = () => {
      gone = true;
      motion?.settle(itemKey);
      safeToRemove?.();
    };
    const fade =
      fades && typeof el.animate === "function"
        ? el.animate([{ opacity: 1 }, { opacity: 0 }], {
            duration: MOTION_FAST_MS,
            easing: cubic(MOTION_EASE_MOVE),
            fill: "forwards",
          })
        : null;
    faded.current ||= fade !== null;
    if (fade === null) {
      remove();
    } else {
      running.push(fade);
      if (flows(as) && !still) {
        running.push(
          el.animate(boxFrames(el).slice(), {
            duration: MOTION_DURATION_MS,
            easing: cubic(MOTION_EASE_MOVE),
            fill: "forwards",
          }),
        );
      }
      guardClicks(el.parentElement);
      Promise.all(running.map((a) => a.finished)).then(remove, () => undefined);
    }
    return () => {
      if (gone) {
        // A menu that closed after the row went inert gave focus back to nothing: hand it on again.
        if (target?.isConnected === true && focusWith(el)) {
          target.focus();
        }
        return;
      }
      // Back before it finished leaving (an Undo within the fade).
      for (const a of running) {
        a.cancel();
      }
      el.inert = false;
      el.removeAttribute("data-exiting");
    };
  }, [present]);
}

/**
 * One row of an `AnimatedList`, drawn as `as` (`li`, `tr`, `div`) with the props given. `itemKey` is the key it is
 * listed under. A row that goes fades out while a list item shrinks to nothing (what is below it flows up with the fade)
 * and a table row, once faded, is passed by the rows after it (`layout`, the spring); a restored one opens its gap the
 * same way, fades in and holds a tint. While it fades out it takes no pointer, focus or screen reader, its list ignores
 * pointer clicks for `CLICK_GUARD_MS`, and a keyboard that was on it lands on the same control in the row that takes its
 * place. A reader who asked for less motion sees the fades and the tint, and the rows snap.
 */
export function AnimatedItem<T extends ItemTag>({
  as,
  itemKey,
  kind = "row",
  ...rest
}: ComponentPropsWithoutRef<T> & {
  readonly as: T;
  readonly itemKey: string;
  /** What keyboard focus may move between when a row goes: rows of one kind (a table's group rows are another). */
  readonly kind?: string;
}) {
  const { arrivals, faded, motion, version } = useContext(ListContext);
  // Rows drawn with the list's first draw are told `initial: false`; a row that joins later is not.
  const late = useContext(PresenceContext)?.initial !== false;
  const [present, safeToRemove] = usePresence();
  const still = useReducedMotion();
  const node = useRef<HTMLElement | null>(null);
  // How it arrived: read once, as it mounts.
  const [entrance] = useState<Entrance>(() =>
    motion?.restored.has(itemKey) === true ? "restored" : arrivals && late ? "arrived" : null,
  );
  const last = useLastFocused(node);
  useEnterAnimation(node, { as, entrance, itemKey, motion, still });
  useExitAnimation(node, { as, faded, itemKey, last, motion, present, safeToRemove, still });
  if (!flows(as)) {
    // One component type per tag, whose props are the tag's own: the per-tag unions of Motion's types do not unify.
    const Tag: ElementType = m[as];
    return (
      // The row's own presence is ours to end: Motion's element only animates its layout.
      <PresenceContext value={null}>
        <Tag
          {...rest}
          data-animated-item={kind}
          layout="position"
          layoutDependency={version}
          ref={node}
          transition={{ layout: LAYOUT_SPRING }}
        />
      </PresenceContext>
    );
  }
  return createElement(as, { ...rest, "data-animated-item": kind, ref: node });
}
