import type { HtmlElement, HtmlParser } from "@overlord/core/asks/htmlParser";

/** The browser's `DOMParser` as `@overlord/core`'s HTML parser: an ask form's HTML, its `<html>` element returned. */
export const browserHtmlParser: HtmlParser = (html) => {
  const root: HtmlElement = new DOMParser().parseFromString(html, "text/html").documentElement;
  return root;
};
