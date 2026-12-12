import { serve, takeUnmatched } from "@overlord/api/testing/fakeOverlordd";
import { cleanup } from "@testing-library/react";
import { afterEach, beforeEach } from "vitest";
import { setHtmlParser } from "../asks/htmlParser";

type DomParser = new () => {
  parseFromString(html: string, type: "text/html"): { readonly documentElement: unknown };
};

// A test under the jsdom environment parses ask forms with jsdom's DOMParser, as the web app does with the browser's.
const JsdomParser = (globalThis as { DOMParser?: DomParser }).DOMParser;
if (JsdomParser !== undefined) {
  setHtmlParser(
    (html) => new JsdomParser().parseFromString(html, "text/html").documentElement as HtmlElement,
  );
}

// The same ground the web's unit setup lays, for the tests that render hooks here: a fake overlordd that fails the test
// on a request no route answered, and no component left mounted into the next test.
beforeEach(() => {
  takeUnmatched();
  serve({});
});

afterEach(() => {
  cleanup();
  const missed = takeUnmatched();
  if (missed.length > 0) {
    throw new Error(`requests no fakeOverlordd route answered: ${missed.join(", ")}`);
  }
});
