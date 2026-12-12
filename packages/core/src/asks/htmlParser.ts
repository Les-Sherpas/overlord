/**
 * The HTML an `ask` form arrives as, read through the smallest DOM surface the reader needs. The platform registers
 * its parser once at startup with `setHtmlParser` (the web app: the browser's `DOMParser`, `web/src/htmlParser.ts`).
 */

/** A node of the parsed form: an element (`nodeType` 1) or text (`nodeType` 3, `textContent` its characters). */
export interface HtmlNode {
  readonly nodeType: number;
  readonly textContent: string | null;
}

export interface HtmlElement extends HtmlNode {
  readonly localName: string;
  readonly children: Iterable<HtmlElement>;
  readonly childNodes: Iterable<HtmlNode>;
  getAttribute(name: string): string | null;
  hasAttribute(name: string): boolean;
  querySelector(selector: string): HtmlElement | null;
  querySelectorAll(selector: string): Iterable<HtmlElement>;
}

/** Parses `html` and returns the document's root (`<html>`) element. */
export type HtmlParser = (html: string) => HtmlElement;

const ELEMENT_NODE = 1;
const TEXT_NODE = 3;

export function isElement(node: HtmlNode): node is HtmlElement {
  return node.nodeType === ELEMENT_NODE;
}

export function isText(node: HtmlNode): boolean {
  return node.nodeType === TEXT_NODE;
}

let registered: HtmlParser | null = null;

/** Makes `parser` the one `parseHtml` uses. */
export function setHtmlParser(parser: HtmlParser): void {
  registered = parser;
}

/** `html` parsed by the registered parser. */
export function parseHtml(html: string): HtmlElement {
  if (registered === null) {
    throw new Error("@overlord/core: no HTML parser; call setHtmlParser(parser) at startup");
  }
  return registered(html);
}
