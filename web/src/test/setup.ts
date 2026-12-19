import { setPlatform } from "@overlord/api/platform";
import { serve, takeUnmatched } from "@overlord/api/testing/fakeOverlordd";
import { setHtmlParser } from "@overlord/core/asks/htmlParser";
import { cleanup, configure } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";
import { forgetLensHeights } from "@/features/lenses/LensBody";
import { notifications } from "@/lib/notify";
import { composerDrafts } from "../features/chat/drafts";
import { conversations, transcriptDepths } from "../features/chat/transcriptDepths";
import { browserHtmlParser } from "../htmlParser";
import { webPlatform } from "../platform";
import { FakeEventSource } from "./fakeEventSource";
import { stubMatchMedia } from "./matchMedia";

// A loaded CI runner renders a route in over a second: `findBy*`/`waitFor` wait up to 4 s (still under vitest's per-test
// timeout) instead of testing-library's 1 s default, so a slow machine never reads as a missing element.
configure({ asyncUtilTimeout: 4000 });

setPlatform(webPlatform);
setHtmlParser(browserHtmlParser);

// jsdom has none: the dashboard measures its width with one. Assigned, not stubbed, so a test's `unstubAllGlobals` keeps it;
// a test that needs a size sets its own.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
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
  // Each test opens a fresh page in a fresh tab: no chat's draft or loaded depth from the one before.
  // The scripts' tests run under node: no page, no drafts.
  if (typeof window !== "undefined") {
    window.localStorage.clear();
    window.sessionStorage.clear();
    composerDrafts.clearVisit();
    transcriptDepths.clearVisit();
    conversations.clear();
    forgetLensHeights();
  }
  const missed = takeUnmatched();
  if (missed.length > 0) {
    throw new Error(`requests no fakeOverlordd route answered: ${missed.join(", ")}`);
  }
});
