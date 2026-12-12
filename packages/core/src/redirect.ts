/**
 * Where a fresh login goes: `target` when it is a path on `origin`, else `/`. A crafted `?redirect=` must not carry
 * the login away: `//elsewhere` and `/\elsewhere` both start with a slash, yet a browser resolves them to another host.
 */
export function sameOrigin(target: string | undefined, origin: string): string {
  if (target === undefined || !target.startsWith("/")) {
    return "/";
  }
  try {
    return new URL(target, origin).origin === origin ? target : "/";
  } catch {
    return "/";
  }
}
