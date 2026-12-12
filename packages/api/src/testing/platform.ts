import type { ApiPlatform } from "../platform";

/** A platform for unit tests that needs no DOM: no cookie, no stream, no passkey, a foreground app. */
export function testPlatform(overrides: Partial<ApiPlatform> = {}): ApiPlatform {
  return {
    baseUrl: "http://workspace.test",
    credentials: "include",
    openEventStream: () => {
      throw new Error("testPlatform: no event stream; pass openEventStream");
    },
    passkeys: {
      create: () => Promise.reject(new Error("testPlatform: no passkeys; pass passkeys")),
      get: () => Promise.reject(new Error("testPlatform: no passkeys; pass passkeys")),
    },
    readCsrfCookie: () => null,
    visibility: { isHidden: () => false, subscribe: () => () => undefined },
    ...overrides,
  };
}
