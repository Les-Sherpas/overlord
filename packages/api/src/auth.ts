import { type QueryClient, queryOptions } from "@tanstack/react-query";
import { getApiAuthMeQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiAuthMe, postApiAuthGooglePaste } from "./client/sdk.gen";
import { dropCsrf, rememberCsrf } from "./csrf";
import { messageOf } from "./errors";
import { platform } from "./platform";

/** overlordd answered 401: no session, or it expired or was revoked. Anything else is an error, not a login. */
export class SessionGone extends Error {}

/** overlordd refused an auth request with `status` and its `{error}` text; status 0 means it never answered. */
export class AuthRefused extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/** Sign-out's local half: every cached read and the remembered CSRF token go, so nothing of the old session is sent. */
export function dropSession(queryClient: QueryClient): void {
  dropCsrf();
  queryClient.clear();
}

/**
 * Who the session cookie names, under the generated `me` key (the 401 interceptor invalidates that key). The
 * status decides: only a 401 is `SessionGone`, so an overlordd that is down or failing closed is not mistaken for a
 * logout. Its `csrf` member is remembered: a Google sign-in lands by redirect, so `me` is the first answer that
 * carries the new session's token where the platform cannot read overlordd's cookie.
 */
export const meQuery = queryOptions({
  queryFn: async ({ signal }) => {
    const { data, error, response } = await getApiAuthMe({ signal });
    if (data !== undefined) {
      rememberCsrf(data.csrf);
      return data;
    }
    if (response?.status === 401) {
      throw new SessionGone(messageOf(error));
    }
    throw new AuthRefused(response?.status ?? 0, messageOf(error));
  },
  queryKey: getApiAuthMeQueryKey(),
  retry: false,
});

/**
 * Where the browser goes to sign in with Google: overlordd's `start`, which redirects to Google and, once Google
 * returns, to `redirect` (an in-app path; overlordd falls back to `/` without one). A navigation, never a fetch.
 */
export function googleStartUrl(redirect?: string): string {
  const start = `${platform().baseUrl}/api/auth/google/start`;
  return redirect === undefined ? start : `${start}?redirect=${encodeURIComponent(redirect)}`;
}

/**
 * Finish a Google sign-in whose callback could not load here (a browser on another machine than overlordd's loopback
 * listener): `url` is the dead page's address, carrying Google's `code` and `state`. overlordd answers `{}` and sets
 * the session as cookies, so the session itself is read back through `meQuery`, which caches it and remembers its
 * CSRF token before this resolves.
 */
export async function pasteCallback(queryClient: QueryClient, url: string): Promise<void> {
  const { data, error, response } = await postApiAuthGooglePaste({ body: { url } });
  if (data === undefined) {
    throw new AuthRefused(response?.status ?? 0, messageOf(error));
  }
  // The paste's own answer is `{}`; the session it set is read back here, so the caller leaves with the cache warm
  // and the CSRF token adopted.
  await queryClient.fetchQuery({ ...meQuery, staleTime: 0 });
}
