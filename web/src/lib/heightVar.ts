/**
 * A ref that keeps the CSS variable `name` on its element's parent at the element's height, for what sticks under a
 * sticky bar: the variable reaches the parent's whole subtree. Build it once, outside a component, so React keeps one
 * ref. jsdom has no ResizeObserver: there the variable stays unset, and a `var(name, …)` reads its fallback.
 */
export function heightVar(
  name: `--${string}`,
): (el: HTMLElement | null) => (() => void) | undefined {
  return (el) => {
    const parent = el?.parentElement;
    if (el == null || parent == null || typeof ResizeObserver === "undefined") {
      return undefined;
    }
    const observer = new ResizeObserver(() => {
      parent.style.setProperty(name, `${el.offsetHeight}px`);
    });
    observer.observe(el, { box: "border-box" });
    return () => {
      observer.disconnect();
      parent.style.removeProperty(name);
    };
  };
}
