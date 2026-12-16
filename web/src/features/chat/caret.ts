/**
 * Where a character of a textarea is drawn: a textarea gives no coordinates for its text, so a hidden copy with the same
 * box, font and wrapping holds the text up to that character and a marker after it, and the marker's place is the
 * character's. Measured once per call and removed, so nothing stays in the page.
 */

/** The styles that decide where a textarea's text wraps and lands. */
const COPIED = [
  "boxSizing",
  "width",
  "borderTopWidth",
  "borderRightWidth",
  "borderBottomWidth",
  "borderLeftWidth",
  "paddingTop",
  "paddingRight",
  "paddingBottom",
  "paddingLeft",
  "fontFamily",
  "fontSize",
  "fontSizeAdjust",
  "fontStyle",
  "fontVariant",
  "fontWeight",
  "fontStretch",
  "letterSpacing",
  "lineHeight",
  "tabSize",
  "textIndent",
  "textTransform",
  "wordSpacing",
] as const;

/** The top-left of the character at `index` in `box`, and its line's height, in px from the box's own top-left. */
export function caretPoint(
  box: HTMLTextAreaElement,
  index: number,
): { readonly left: number; readonly top: number; readonly height: number } {
  const style = getComputedStyle(box);
  const copy = document.createElement("div");
  for (const name of COPIED) {
    copy.style[name] = style[name];
  }
  copy.style.position = "absolute";
  copy.style.visibility = "hidden";
  copy.style.top = "0";
  copy.style.left = "-9999px";
  copy.style.whiteSpace = "pre-wrap";
  copy.style.overflowWrap = "break-word";
  copy.style.overflow = "hidden";
  copy.textContent = box.value.slice(0, index);
  const marker = document.createElement("span");
  // Something to measure even at a line's end: the next character, or a zero-width space.
  marker.textContent = box.value.slice(index, index + 1) || "\u200b";
  copy.append(marker);
  document.body.append(copy);
  try {
    const lineHeight = Number.parseFloat(style.lineHeight);
    return {
      height: Number.isFinite(lineHeight) ? lineHeight : marker.offsetHeight,
      left: marker.offsetLeft - box.scrollLeft,
      top: marker.offsetTop - box.scrollTop,
    };
  } finally {
    copy.remove();
  }
}
