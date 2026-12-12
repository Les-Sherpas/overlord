import { setPlatform } from "@overlord/api/platform";
import { serve, takeUnmatched } from "@overlord/api/testing/fakeOverlordd";
import { setHtmlParser } from "@overlord/core/asks/htmlParser";
import { cleanup, configure } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";
import { composerDrafts } from "../features/chat/drafts";
import { notifications } from "../features/notify/notify";
import { browserHtmlParser } from "../htmlParser";
import { webPlatform } from "../platform";
import { FakeEventSource } from "./fakeEventSource";
import { stubMatchMedia } from "./matchMedia";

// A loaded CI runner renders a route in over a second: `findBy*`/`waitFor` wait up to 4 s (still under vitest's per-test
// timeout) instead of testing-library's 1 s default, so a slow machine never reads as a missing element.
configure({ asyncUtilTimeout: 4000 });

setPlatform(webPlatform);
setHtmlParser(browserHtmlParser);

beforeEach(() => {
  FakeEventSource.all = [];
  vi.stubGlobal("EventSource", FakeEventSource);
  stubMatchMedia(false);
  takeUnmatched();
  serve({});
});

afterEach(() => {
  cleanup();
  notifications.clear();
  // Each test opens a fresh page: no chat's draft from the one before.
  // The scripts' tests run under node: no page, no drafts.
  if (typeof window !== "undefined") {
    window.localStorage.clear();
    composerDrafts.clearVisit();
  }
  const missed = takeUnmatched();
  if (missed.length > 0) {
    throw new Error(`requests no fakeOverlordd route answered: ${missed.join(", ")}`);
  }
});
