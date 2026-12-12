/**
 * The session's CSRF token, which every mutation sends as `x-overlord-csrf`. overlordd sets it as the readable
 * `overlord_csrf` cookie and also returns it from `/api/auth/login` and `/api/auth/me`: the cookie is the truth when
 * the platform can read overlordd's cookies (the web app on overlordd's origin, through the dev proxy), the remembered
 * value when it cannot (`baseUrl` points elsewhere, a native app).
 */
import { platform } from "./platform";

let remembered: string | null = null;

export function rememberCsrf(token: string): void {
  remembered = token;
}

/**
 * Drop the remembered token if a 401 says its session is gone: `sentWith` is the token the refused request went out
 * under, so a late 401 from before a new sign-in leaves the new session's token alone.
 */
export function forgetCsrf(sentWith: string | null): void {
  if (remembered === sentWith) {
    remembered = null;
  }
}

/** Drop the remembered token whatever it was: the owner signed out. */
export function dropCsrf(): void {
  remembered = null;
}

export function csrfToken(): string | null {
  return platform().readCsrfCookie() ?? remembered;
}
