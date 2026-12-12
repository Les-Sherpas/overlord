/** iOS's default body size at the standard text size setting (Apple HIG, Typography: 17 pt). */
const IOS_BODY_PX = 17;

/**
 * How much iOS's text size setting scales the chat: WebKit exposes Dynamic Type to a page only through the
 * `-apple-system-body` font keyword, so a probe set in it is read and compared with the 17 px default. 1 anywhere else:
 * there the browser's own text size reaches the chat through `rem`. On macOS the keyword is a fixed 13 px UI size, which
 * says nothing of the reader, hence the touch-screen test.
 */
export function osTextScale(): number {
  if (
    typeof CSS === "undefined" ||
    !CSS.supports("font", "-apple-system-body") ||
    !globalThis.matchMedia?.("(pointer: coarse)").matches
  ) {
    return 1;
  }
  const probe = document.createElement("span");
  probe.setAttribute("aria-hidden", "true");
  probe.style.cssText = "position:absolute;visibility:hidden;font:-apple-system-body";
  document.body.append(probe);
  const px = Number.parseFloat(getComputedStyle(probe).fontSize);
  probe.remove();
  return px > 0 ? px / IOS_BODY_PX : 1;
}
