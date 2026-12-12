import { type QueryClient, queryOptions } from "@tanstack/react-query";
import { z } from "zod";
import {
  getApiAuthEnrollmentQueryKey,
  getApiAuthMeQueryKey,
} from "./client/@tanstack/react-query.gen";
import {
  getApiAuthEnrollment,
  getApiAuthMe,
  postApiAuthLogin,
  postApiAuthLoginOptions,
  postApiAuthRegister,
  postApiAuthRegisterOptions,
} from "./client/sdk.gen";
import type { LoginOptions } from "./client/types.gen";
import { dropCsrf, rememberCsrf } from "./csrf";
import { messageOf } from "./errors";
import { type PasskeyMediation, platform } from "./platform";

/** overlordd answered 401: no session, or it expired or was revoked. Anything else is an error, not a login. */
export class SessionGone extends Error {}

/** overlordd refused a passkey request with `status` and its `{error}` text; status 0 means it never answered. */
export class AuthRefused extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

/**
 * overlordd answered 2xx with a body this build does not read (a web bundle and an overlordd of different versions).
 * `mayHaveSaved`: the answer was to the final registration request, so overlordd may have kept the passkey.
 */
export class AuthUnreadable extends Error {
  readonly mayHaveSaved: boolean;

  constructor(mayHaveSaved: boolean) {
    super("the answer did not have the shape this page expects");
    this.mayHaveSaved = mayHaveSaved;
  }
}

/**
 * The page never sent the request: its body failed the generated schema, as a browser's passkey answer can when it
 * leaves out a member overlordd's contract requires. Nothing reached overlordd, so it is no outage and no refusal.
 */
export class AuthUnsendable extends Error {}

/** The CSRF token a session brings besides the `me` cache; every path that learns a session goes through here. */
function adoptSession<T extends { readonly csrf: string }>(session: T): T {
  rememberCsrf(session.csrf);
  return session;
}

/** Sign-out's local half: every cached read and the remembered CSRF token go, so nothing of the old session is sent. */
export function dropSession(queryClient: QueryClient): void {
  dropCsrf();
  queryClient.clear();
}

/**
 * Who the session cookie names, under the generated `me` key (the 401 interceptor invalidates that key). The
 * status decides: only a 401 is `SessionGone`, so an overlordd that is down or failing closed is not mistaken for a
 * logout.
 */
export const meQuery = queryOptions({
  queryFn: async ({ signal }) => {
    const { data, error, response } = await getApiAuthMe({ signal });
    if (data !== undefined) {
      return adoptSession(data);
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
 * Whether this Overlord waits for its first passkey (`open`): a fresh install, or an upgrade that cleared the passkeys.
 * The sign-in page then offers the enrollment, and the enrollment page asks for no sign-in.
 */
export const enrollmentQuery = queryOptions({
  queryFn: async ({ signal }) => {
    const { data, error, response } = await getApiAuthEnrollment({ signal });
    if (data !== undefined) {
      return data;
    }
    throw new AuthRefused(response?.status ?? 0, messageOf(error));
  },
  queryKey: getApiAuthEnrollmentQueryKey(),
  retry: false,
});

/**
 * The answer's data; an `AuthUnsendable` for a body the generated schema refused before sending; an `AuthUnreadable`
 * for a 2xx whose body failed the generated schema; else an `AuthRefused` carrying the status (0 when the request
 * never got one).
 */
async function answered<T>(
  pending: Promise<{
    readonly data: T | undefined;
    readonly error: unknown;
    readonly response?: Response | undefined;
  }>,
): Promise<T> {
  const { data, error, response } = await pending;
  if (data !== undefined) {
    return data;
  }
  if (response === undefined && error instanceof z.ZodError) {
    throw new AuthUnsendable(z.prettifyError(error));
  }
  if (response?.ok === true) {
    throw new AuthUnreadable(false);
  }
  throw new AuthRefused(response?.status ?? 0, messageOf(error));
}

/** A login challenge; it stays usable until a login is posted with it or it expires. */
export function loginOptions(signal?: AbortSignal): Promise<LoginOptions> {
  return answered(postApiAuthLoginOptions({ signal: signal ?? null }));
}

/**
 * The passkey login: options (`options` when a challenge is already in hand), the browser's assertion, then the
 * session overlordd sets as cookies. `signal` abandons the prompt; `mediation: "conditional"` offers the passkey in a
 * field's autofill instead of a prompt.
 */
export async function signIn(
  queryClient: QueryClient,
  request: {
    readonly signal?: AbortSignal;
    readonly mediation?: PasskeyMediation;
    readonly options?: Promise<LoginOptions> | undefined;
  } = {},
): Promise<void> {
  const { options, ...prompt } = request;
  const json = await (options ?? loginOptions(prompt.signal));
  const credential = await platform().passkeys.get(json, prompt);
  const session = await answered(
    postApiAuthLogin({ body: { challenge: json.challenge, credential } }),
  );
  queryClient.setQueryData(meQuery.queryKey, adoptSession(session));
}

/**
 * Register a passkey: with the enrollment token while the workspace has none, else with the fresh session overlordd asks
 * for (the cookie and the CSRF interceptor carry it). `signal` abandons it up to the browser's prompt; the final
 * request is never cut short, since overlordd may already be saving the passkey.
 */
export async function register(enrollToken: string | null, signal?: AbortSignal): Promise<void> {
  const headers = enrollToken === null ? {} : { "x-overlord-enroll": enrollToken };
  const options = await answered(postApiAuthRegisterOptions({ headers, signal: signal ?? null }));
  const credential = await platform().passkeys.create(
    options,
    signal === undefined ? {} : { signal },
  );
  try {
    await answered(
      postApiAuthRegister({ body: { challenge: options.challenge, credential }, headers }),
    );
  } catch (thrown) {
    throw thrown instanceof AuthUnreadable ? new AuthUnreadable(true) : thrown;
  }
}
