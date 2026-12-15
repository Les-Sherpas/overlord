/**
 * What the screen shows, as CSS: `--viewport-height` and `--viewport-top` on the root, the visual viewport's height and
 * its offset from the layout's top, and `data-keyboard` while an on-screen keyboard takes the bottom of the screen.
 * iOS Safari (and an installed PWA on it) does not shrink the layout when its keyboard opens: the page keeps its full
 * height under the keyboard and the browser pans it. The shell, fixed to these two values, stays exactly the part
 * left visible, so the composer and its Send button sit right above the keyboard. Chrome on Android resizes the layout
 * itself (`interactive-widget=resizes-content` in index.html); the values then match the window. A pinch-zoom changes
 * the visual viewport too: while zoomed (`scale` ≠ 1) the values go back to the window's, so zooming never shrinks
 * the page.
 */

/** A keyboard takes at least this much of the window's height; a browser bar showing or hiding takes less. */
const KEYBOARD_MIN_PX = 120;

/** Follows `view` (the browser's visual viewport) onto `root`; returns the stop. */
export function trackVisualViewport(
  root: HTMLElement,
  view: VisualViewport,
  window: Pick<Window, "innerHeight">,
): () => void {
  const apply = () => {
    const zoomed = Math.abs(view.scale - 1) > 0.01;
    const height = zoomed ? window.innerHeight : view.height;
    const top = zoomed ? 0 : view.offsetTop;
    root.style.setProperty("--viewport-height", `${Math.round(height)}px`);
    root.style.setProperty("--viewport-top", `${Math.round(top)}px`);
    root.toggleAttribute("data-keyboard", window.innerHeight - height >= KEYBOARD_MIN_PX);
  };
  apply();
  view.addEventListener("resize", apply);
  view.addEventListener("scroll", apply);
  return () => {
    view.removeEventListener("resize", apply);
    view.removeEventListener("scroll", apply);
  };
}

let started = false;

/** Starts following this page's visual viewport, once; a browser without one keeps the CSS defaults (`100svh`, 0). */
export function startVisualViewport(): void {
  const view = globalThis.visualViewport;
  if (started || view === null || view === undefined) {
    return;
  }
  started = true;
  trackVisualViewport(document.documentElement, view, globalThis.window);
}
