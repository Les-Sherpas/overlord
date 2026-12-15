import type { CatStripProps } from "@spare-cycles/cats/react";
import {
  type ComponentType,
  createContext,
  lazy,
  Suspense,
  useContext,
  useEffect,
  useLayoutEffect,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { useCats, useCatsRoster } from "./store";

const NoCats: ComponentType<CatStripProps> = () => null;

/**
 * Loaded on demand: with the cats off nothing is downloaded. A chunk that fails to load renders nothing; a
 * distraction never blanks the app.
 */
const CatStrip = lazy<ComponentType<CatStripProps>>(() =>
  import("@spare-cycles/cats/react").catch((error: unknown) => {
    console.error("cats: unavailable", error);
    return { default: NoCats };
  }),
);

/**
 * The cats along a floor, once this browser turns them on: a zero-height anchor (`anchor`'s classes, in the flow by
 * default) gives the floor's height, and the strip walks on it across the whole viewport width. The strip's box is
 * portalled to `body`, `fixed` from the left edge to the right one, so no pane's `overflow` clips it; `contain` makes it
 * the containing block of the strip (which the package positions `fixed`) and its stacking context; `z-float` puts it
 * over the page and under every overlay.
 */
export function CatStripGate({ anchor = "h-0 shrink-0" }: { readonly anchor?: string }) {
  const on = useCats();
  const cats = useCatsRoster();
  const [floor, setFloor] = useState<HTMLDivElement | null>(null);
  const top = useFloorTop(floor);
  if (!on) {
    return null;
  }
  return (
    <div aria-hidden="true" className={anchor} data-cats-anchor="" ref={setFloor}>
      {top === null
        ? null
        : createPortal(
            <div
              aria-hidden="true"
              className="pointer-events-none fixed inset-x-0 z-float h-22 -translate-y-full [contain:strict]"
              data-cats-floor=""
              style={{ top }}
            >
              <Suspense fallback={null}>
                <CatStrip assets="/cats" cats={cats} />
              </Suspense>
            </div>,
            document.body,
          )}
    </div>
  );
}

/**
 * The anchor's top in the viewport, measured again when its parent resizes (a growing composer) or the viewport does;
 * null while there is no anchor. A top is kept with the anchor it measured, as `useWidth` keeps a width.
 */
function useFloorTop(anchor: HTMLDivElement | null): number | null {
  const [held, setHeld] = useState<{
    readonly anchor: HTMLDivElement;
    readonly top: number;
  } | null>(null);
  useLayoutEffect(() => {
    if (anchor === null) {
      return;
    }
    const measure = () => {
      const top = anchor.getBoundingClientRect().top;
      setHeld((prev) => (prev?.anchor === anchor && prev.top === top ? prev : { anchor, top }));
    };
    measure();
    const parent = anchor.parentElement;
    // jsdom has no ResizeObserver: there the first measure stands.
    const sizes =
      parent === null || typeof ResizeObserver === "undefined" ? null : new ResizeObserver(measure);
    if (parent !== null) {
      sizes?.observe(parent);
    }
    window.addEventListener("resize", measure);
    return () => {
      sizes?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [anchor]);
  return held !== null && held.anchor === anchor ? held.top : null;
}

/**
 * Given by the shell, whose own floor is the bottom of the page area: a page that lays a floor of its own (`CatFloor`)
 * says so through it, and the shell's strip stands down while it is mounted.
 */
export const CatFloorClaim = createContext<((claimed: boolean) => void) | null>(null);

/** A page's own floor for the cats, in place of the shell's: the chat's, on its composer, which they never cover. */
export function CatFloor() {
  const claim = useContext(CatFloorClaim);
  useEffect(() => {
    claim?.(true);
    return () => claim?.(false);
  }, [claim]);
  // Out of the flow at the composer's top edge: no gap of the composer's column moves for it.
  return <CatStripGate anchor="absolute top-0 h-0" />;
}
