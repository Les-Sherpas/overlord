import { AuthRefused } from "@overlord/api/auth";
import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "../vocab";

/**
 * A failed Google sign-in as the owner reads it. `detail`: overlordd's own words, for a disclosure; null when they
 * would add nothing (an HTML page) or when there are none (a callback's refusal arrives as a slug).
 */
export type AuthTrouble = {
  readonly text: string;
  readonly detail: string | null;
};

/** Advice with no server words behind it. */
function plain(text: string): AuthTrouble {
  return { detail: null, text };
}

/**
 * The advice for each refusal of a Google sign-in, by the slug overlordd names it with in
 * `crates/overlord/src/api/routes/auth.rs`: the callback's `/login?error=<slug>` and a refused paste's `{error}`.
 */
function slugAdvice(): Readonly<Record<string, string>> {
  const workspace = word(NO_VOCAB, "workspace");
  return {
    disabled: `No Google account is allowed to sign in to this ${workspace} yet. Add yours to the allowlist ("OVERLORD_AUTH_ALLOW") in overlordd.json, then sign in.`,
    exchange:
      "Google didn't confirm the sign-in. Try again; if it repeats, check that this Mac can reach Google.",
    expired: "That sign-in took too long or was already used. Sign in with Google again.",
    "not-allowed": `That Google account isn't allowed to sign in to this ${workspace}. Sign in with an allowed account, or add this one to the allowlist ("OVERLORD_AUTH_ALLOW") in overlordd.json.`,
    unconfigured: `Google sign-in is off: this ${workspace} has no Google OAuth client of its own yet. Add a Google "Desktop app" OAuth client's id and secret to overlordd.json ("OVERLORD_GOOGLE_CLIENT_ID", "OVERLORD_GOOGLE_CLIENT_SECRET"), then sign in.`,
  };
}

/**
 * The refusal overlordd's Google callback redirected to `/login?error=<slug>` with. The slug comes from the address
 * bar, so one this build does not know (an older or newer overlordd, an edited address) still gets advice.
 */
export function explainSlug(slug: string): AuthTrouble {
  const advice = slugAdvice();
  // `hasOwn`: a slug such as `constructor` must not read the object's prototype.
  const known = Object.hasOwn(advice, slug) ? advice[slug] : undefined;
  return plain(known ?? "The sign-in didn't complete. Sign in with Google again.");
}

/**
 * What a thrown error means to the owner: a pasted callback address overlordd refused, or a session check that
 * failed for another reason than no session. A paste refused the way the callback refuses carries the same slug as
 * its `{error}`, and gets the same advice; otherwise by status first, then by the refusals that have their own remedy.
 */
export function explainAuth(thrown: unknown): AuthTrouble {
  if (!(thrown instanceof AuthRefused)) {
    return plain("Something went wrong. Try again.");
  }
  if (thrown.status === 403 && Object.hasOwn(slugAdvice(), thrown.message)) {
    return explainSlug(thrown.message);
  }
  // An HTML error page is markup, not words.
  const detail = thrown.message.startsWith("<") ? null : thrown.message;
  return { detail, text: refusalAdvice(thrown) };
}

/** overlordd's refusals that call for their own advice. */
const ORIGIN = "origin mismatch";

function refusalAdvice(refused: AuthRefused): string {
  const workspace = word(NO_VOCAB, "workspace");
  if (refused.status === 0 || (refused.status >= 502 && refused.status <= 504)) {
    return `The ${workspace} isn't answering. Check that it is running on your Mac, then try again.`;
  }
  if (refused.status >= 500) {
    return `The ${workspace} hit an error. Try again; if it repeats, restart it from the Mac app.`;
  }
  if (refused.status === 429) {
    return "Too many attempts. Wait a minute, then try again.";
  }
  if (refused.message === ORIGIN) {
    return `This address isn't one the ${workspace} accepts. Open the app from the Mac app instead.`;
  }
  if (refused.status === 400) {
    return "That isn't the address Google left you on. Copy the whole address of the page that didn't load, then paste it again.";
  }
  return "The sign-in wasn't accepted. Sign in with Google again.";
}
