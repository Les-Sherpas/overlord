/**
 * iOS Safari zooms the page into a field whose text is under 16px as it takes the focus, and stays zoomed. The composer
 * draws at the chat's own size, under 16px at the smaller Reading steps, so on iOS the viewport gets `maximum-scale=1`:
 * WebKit honours it for that automatic zoom and, since iOS 10, ignores it for a pinch, so the reader can still zoom.
 * Elsewhere the viewport is left alone: Android Chrome would honour it for pinches too, and never zooms on focus.
 */

/** Whether the browser is iOS or iPadOS WebKit: an iPhone, or an iPad, whose agent reads as a Mac's but has touch. */
export function isIosWebKit(agent: string, maxTouchPoints: number): boolean {
  return /iPhone|iPad|iPod/u.test(agent) || (/Macintosh/u.test(agent) && maxTouchPoints > 1);
}

/** Adds `maximum-scale=1` to the page's viewport on iOS, once; anywhere else it changes nothing. */
export function stopIosFocusZoom(
  doc: Document = document,
  nav: Pick<Navigator, "userAgent" | "maxTouchPoints"> = navigator,
): void {
  if (!isIosWebKit(nav.userAgent, nav.maxTouchPoints)) {
    return;
  }
  const meta = doc.querySelector<HTMLMetaElement>('meta[name="viewport"]');
  if (meta === null || /maximum-scale/u.test(meta.content)) {
    return;
  }
  meta.content = `${meta.content}, maximum-scale=1`;
}
