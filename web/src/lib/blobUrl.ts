/** How long an object URL handed to a download or a new tab stays alive before it is revoked. */
export const REVOKE_AFTER_MS = 60_000;

/**
 * An object URL for `blob` that revokes itself after `REVOKE_AFTER_MS`. The browser starts a download, or a new tab
 * loads the URL, after the call that hands it over returns: a URL revoked at once can fail it.
 */
export function revokingUrl(blob: Blob): string {
  const url = URL.createObjectURL(blob);
  setTimeout(() => URL.revokeObjectURL(url), REVOKE_AFTER_MS);
  return url;
}
