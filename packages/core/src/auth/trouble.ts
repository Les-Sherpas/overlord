import { AuthRefused } from "@overlord/api/auth";
import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "../vocab";
import { troubleText } from "./trouble.i18n";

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
    disabled: troubleText("disabled", { workspace }),
    exchange: troubleText("exchange"),
    expired: troubleText("expired"),
    "not-allowed": troubleText("notAllowed", { workspace }),
    unconfigured: troubleText("unconfigured", { workspace }),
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
  return plain(known ?? troubleText("incomplete"));
}

/**
 * What a thrown error means to the owner: a pasted callback address overlordd refused, or a session check that
 * failed for another reason than no session. A paste refused the way the callback refuses carries the same slug as
 * its `{error}`, and gets the same advice; otherwise by status first, then by the refusals that have their own remedy.
 */
export function explainAuth(thrown: unknown): AuthTrouble {
  if (!(thrown instanceof AuthRefused)) {
    return plain(troubleText("failed"));
  }
  if (thrown.status === 403 && Object.hasOwn(slugAdvice(), thrown.message)) {
    return explainSlug(thrown.message);
  }
  // An HTML error page is markup, not words.
  const detail = thrown.message.startsWith("<") ? null : thrown.message;
  return { detail, text: refusalAdvice(thrown) };
}

/** overlordd's refusals that call for their own advice. */
// i18n-ignore: overlordd's refusal text, matched as is
const ORIGIN = "origin mismatch";

function refusalAdvice(refused: AuthRefused): string {
  const workspace = word(NO_VOCAB, "workspace");
  if (refused.status === 0 || (refused.status >= 502 && refused.status <= 504)) {
    return troubleText("notAnswering", { workspace });
  }
  if (refused.status >= 500) {
    return troubleText("serverError", { workspace });
  }
  if (refused.status === 429) {
    return troubleText("tooMany");
  }
  if (refused.message === ORIGIN) {
    return troubleText("origin", { workspace });
  }
  if (refused.status === 400) {
    return troubleText("badPaste");
  }
  return troubleText("refused");
}
