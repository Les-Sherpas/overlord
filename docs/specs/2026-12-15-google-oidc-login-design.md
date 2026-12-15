# Google OIDC login replaces passkeys

2026-12-15 · Branch `usninic-kuba-n8J-` · one pull request to `main`.

## Decisions (approved)

- Passkeys go entirely: routes, store, webauthn-rs, enrollment token, `/enroll` page. No fallback path.
- Who signs in: an email allowlist in `overlordd.json` (`auth.allow`, comma-separated, case-insensitive). Empty list = nobody signs in; the login card says so.
- Overlord ships no Google OAuth client: no client id or secret is in the source, the binary or the release pipeline. Each install registers its own, of type **Desktop app**, and configures it (see Config). A shared secret committed for 6b724011b's branch leaked publicly (commit 92f4738, PR #203's refs) and is revoked in the console; the leaks gate now refuses any `GOCSPX-` literal.
- Everything else is the boring default: authorization code + PKCE (S256), the backend exchanges the code and reads the profile straight from Google's token and userinfo endpoints over TLS — no JWT/JWKS verification, because nothing is trusted but Google's own endpoints. Sessions, CSRF, rate limits, audit rows and Origin guards are unchanged.

## Flow

1. The login card links to `GET /api/auth/google/start?redirect=<path>` (browser navigation, same tab).
2. `start` mints a random `state`, stores `{pkce_verifier, redirect}` in the existing `web_challenges` table under a new `google` kind (single-use, 5-minute life, existing sweep), and 302s to Google's authorization endpoint with `client_id`, `redirect_uri`, `response_type=code`, `scope=openid email`, `state`, `code_challenge`/`code_challenge_method=S256`.
   `redirect_uri` is derived from the request's own scheme and Host when that Host is loopback (`localhost` or `127.0.0.1`), so the session cookie lands on the host the browser actually uses; otherwise (a tailnet hostname) it is fixed to `http://127.0.0.1:<this listener's port>/api/auth/google/callback` and the login card offers the paste path.
3. Google returns to `GET /api/auth/google/callback?code&state`. The handler consumes the state once, exchanges the code (+ `client_secret`, PKCE verifier) at the token endpoint, and GETs `userinfo` (`sub`, `email`, `email_verified`).
4. The email must be verified and in the allowlist. Match → `create_session` (the same path a passkey login used), an audit row, and a 302 to the state's stored `redirect` (default `/`). Refusal → audit row and a 302 to `/login?error=<slug>`; slugs: `expired` (state spent or old), `not-allowed` (email refused), `exchange` (Google refused the code or the profile call failed), `disabled` (allowlist empty).
5. Remote browser (phone on the tailnet): the loopback callback URL never loads there. The login card offers a paste field; the user copies the dead page's address and submits it to `POST /api/auth/google/paste` with body `{"url": "http://127.0.0.1:…/api/auth/google/callback?code=…&state=…"}`. The handler parses the code and state out of the URL and continues from step 3, answering JSON `{}` plus the session cookies on the origin that made the request (mirrors `mcp_auth`'s paste pattern). Mutating guards without a session: Origin check and the login limiter, like `POST /api/auth/login` today.

After the redirect lands in the app, `meQuery` succeeds and its `csrf` member is adopted (`/api/auth/me` already returns it; `csrf.ts` already prefers the readable cookie).

## Config

- `auth.allow` in `overlordd.json`, read the way `configured_origins` reads `OVERLORD_WEB_ORIGINS` (env `OVERLORD_AUTH_ALLOW`, comma-separated).
- The client id: the setting `auth.google-client-id` (Settings → Secrets, user-only), stored as `OVERLORD_GOOGLE_CLIENT_ID` in `overlordd.json`, else that environment variable. A `GOCSPX-` value is refused there: that is the secret.
- The client secret: the perso secret `GOOGLE_CLIENT_SECRET` (sealed in `state.db`, Settings → Secrets), else `OVERLORD_GOOGLE_CLIENT_SECRET` in `overlordd.json` (0600), else that environment variable. Never logged, never in an audit row.
- Either unset: `start` redirects to `/login?error=unconfigured`; the login page says Google sign-in is off and how to set the client, and the Settings row carries the same warning. Everything but Google sign-in keeps working.
- The client's type: `OVERLORD_GOOGLE_CLIENT_TYPE` in `overlordd.json`, else that environment variable: `desktop` (unset) or `web`; any other value refuses the start. It decides the redirect URI step 2 names: `desktop` as described there; `web` the callback under the `OVERLORD_WEB_ORIGINS` entry whose host is the request's Host, else under the first entry. A `web` client never needs the paste.
- `OVERLORD_GOOGLE_AUTH_URL`, `OVERLORD_GOOGLE_TOKEN_URL`, `OVERLORD_GOOGLE_USERINFO_URL`: endpoint overrides; tests point them at a local fake Google.

### Setting up an install's client

1. Google Cloud Console → APIs & Services → Credentials (Clients) → Create OAuth client ID → Application type **Desktop app**. Google treats a Desktop client as public ("Desktop apps are public clients and cannot keep secrets confidential. Always use PKCE", [native-app guide](https://developers.google.com/identity/protocols/oauth2/native-app)); PKCE (S256) is what binds a code to the overlordd that asked for it. A **Web application** client accepts only registered redirect URIs with their exact port (else `redirect_uri_mismatch`), so it needs `OVERLORD_GOOGLE_CLIENT_TYPE` `web` (step 4).
2. No redirect URI to register: a Desktop client accepts `http://127.0.0.1:<port>` and `http://localhost:<port>` on any port. Overlord's are `http://<localhost|127.0.0.1>:<this listener's port>/api/auth/google/callback` (from a loopback Host), else `http://127.0.0.1:<port>/api/auth/google/callback` with the paste for a remote browser.
3. First sign-in (no panel yet to approve a `secret set`): add `"OVERLORD_GOOGLE_CLIENT_ID"` and `"OVERLORD_GOOGLE_CLIENT_SECRET"` to `overlordd.json`, next to `"OVERLORD_AUTH_ALLOW"`. Signed in, Settings → Secrets can seal the secret as `GOOGLE_CLIENT_SECRET` and the file's key can go.
4. A server reached from other machines (an `https://` origin behind a proxy) can skip the paste with a **Web application** client instead: register `<origin>/api/auth/google/callback` for each `OVERLORD_WEB_ORIGINS` entry as an authorized redirect URI, set its id and secret as above, and set `"OVERLORD_GOOGLE_CLIENT_TYPE": "web"`. Google then returns the browser straight to the app.
5. Rotation: add a new secret to the client in the console, set it (`GOOGLE_CLIENT_SECRET` in Settings → Secrets, or the file), sign in once to prove it, then delete the old secret in the console. Read at each sign-in: no restart.

## Removals (clean cutover)

- Rust: `api/auth/passkey.rs`, `api/auth/passkeys.rs`, the register/login/passkeys/enrollment routes and their `schema.rs` types, `webauthn-rs` from `Cargo.toml`, `Enroll` and `ensure_enroll_token`/`retire_enroll_token` (`api/token.rs`, `api/web.rs`), `WEB_ENROLL_TOKEN_FILE` and its state-dir plumbing, `ChallengeKind::{Login,Register}` → `Google`.
- DB: one new migration dropping `web_passkeys`; `web_sessions`, `web_challenges`, audit stay.
- TS: `packages/api/src/auth/passkeys.ts`, `auth/enrollment.ts`, `signIn`/`register`/`loginOptions`/`enrollmentQuery` and their error classes as the passkey paths used them; `packages/core/src/auth/passkeyModes.ts`, `usePasskeyStep`, `useConditionalSignIn`; `web/src/lib/webauthn.ts` and its tests; the platform's `Passkeys`/`PasskeyMediation` (`packages/api/src/platform.ts`, `testing/platform.ts`); `web/src/routes/enroll.tsx` and `EnrollPage.tsx`; passkey parts of `GateParts.tsx`; the Mac launcher's enroll-token link (`packaging/macos/app/launcher.sh`).
- Kept: `useSession`, `SessionGone`, `dropSession`, logout, `me`, `loginTab.ts`, the `/login` route's `redirect`/`fresh` search params.

## Surface after the change

- `packages/api/src/auth.ts` exports `googleStartUrl(redirect?: string): string`, `pasteCallback(queryClient, url): Promise<void>` (adopts the session), and the kept names above. `trouble.ts` explains the Google slugs.
- The login card is one card: "Sign in with Google" (a link to `googleStartUrl(target)`), the paste field behind a secondary action, and the error/empty-allowlist states.

## Tests

- Rust: happy path (state consumed once, cookies set, audit row, redirect honored), each refusal slug, allowlist matching (case, empty), paste flow, challenge sweep. Fake Google through the endpoint overrides. The old passkey ceremony tests go with the code.
- TS: `auth.ts`'s paste/adopt behavior, `trouble.ts` words, the login card's states. `just openapi` re-blesses the contract; oasdiff breaking must pass (removals are intentional — the err-ignore list gets them if it needs them).
- Checks: `just check`, `just test`, `cd web && bun run gen && bun run gate` (or the recipes the justfile names).

## Out of scope

- The Google Cloud Console registration of each install's client (manual, per install).
- The Mac app's first-run copy beyond `launcher.sh` (its app code lives elsewhere; it should write `auth.allow` at setup).
