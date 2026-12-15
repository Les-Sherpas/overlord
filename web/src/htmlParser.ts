import type { HtmlElement, HtmlParser } from "@overlord/core/asks/htmlParser";

/** The browser's `DOMParser` as `@overlord/core`'s HTML parser: an ask form's HTML, its `<html>` element returned. */
export const browserHtmlParser: HtmlParser = (html) =>
  new DOMParser().parseFromString(html, "text/html").documentElement as unknown as HtmlElement;
