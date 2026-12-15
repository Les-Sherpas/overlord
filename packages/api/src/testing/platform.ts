import type { ApiPlatform } from "../platform";

/** A platform for unit tests that needs no DOM: no cookie, no stream, a foreground app. */
export function testPlatform(overrides: Partial<ApiPlatform> = {}): ApiPlatform {
  return {
    baseUrl: "http://workspace.test",
    credentials: "include",
    openEventStream: () => {
      throw new Error("testPlatform: no event stream; pass openEventStream");
    },
    readCsrfCookie: () => null,
    visibility: { isHidden: () => false, subscribe: () => () => undefined },
    ...overrides,
  };
}
