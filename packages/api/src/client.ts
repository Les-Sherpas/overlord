import type { QueryClient } from "@tanstack/react-query";
import { getApiAuthMeQueryKey } from "./client/@tanstack/react-query.gen";
import { client } from "./client/client.gen";
import { csrfToken, forgetCsrf } from "./csrf";
import { withStatus } from "./errors";
import { type ApiPlatform, setPlatform } from "./platform";

const SAFE = new Set(["GET", "HEAD", "OPTIONS"]);
const ME = "/api/auth/me";

/** The token each request went out under, so a 401 answering a session already replaced forgets nothing. */
const sentUnder = new WeakMap<Request, string | null>();

/**
 * Point the generated client at overlordd through the platform: its base URL, the session cookie on every request, the
 * CSRF token on every mutation. A 401 anywhere means the session is gone, so its token is
 * forgotten and the `me` query is invalidated, which sends the `_authed` layout to `/login`; a 401 from `me` itself is
 * that query's own error, and invalidating it again would refetch forever.
 *
 * The three interceptors are installed once per call, replacing any earlier set: a second call (a test's `beforeEach`)
 * must not stack a second 401 handler.
 */
export function configureApi(host: ApiPlatform, queryClient: QueryClient): void {
  setPlatform(host);
  client.setConfig({ baseUrl: host.baseUrl, credentials: host.credentials });
  client.interceptors.request.clear();
  client.interceptors.response.clear();
  client.interceptors.error.clear();
  client.interceptors.request.use((request) => {
    const token = csrfToken();
    sentUnder.set(request, token);
    if (!SAFE.has(request.method) && token !== null) {
      request.headers.set("x-overlord-csrf", token);
    }
    return request;
  });
  client.interceptors.response.use((response, request) => {
    if (response.status === 401) {
      forgetCsrf(sentUnder.get(request) ?? null);
      if (new URL(request.url).pathname !== ME) {
        void queryClient.invalidateQueries({ queryKey: getApiAuthMeQueryKey() });
      }
    }
    return response;
  });
  client.interceptors.error.use((error, response) =>
    response === undefined ? error : withStatus(error, response.status),
  );
}
