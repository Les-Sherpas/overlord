import { AuthRefused, AuthUnreadable, AuthUnsendable } from "@overlord/api/auth";
import { isPlatformRefusal, WebauthnError } from "@overlord/api/platform";
import { NO_VOCAB } from "@overlord/api/vocab";
import { word } from "../vocab";

/**
 * A failed passkey step as the owner reads it. `signInFirst`: the way forward is signing in with an existing passkey
 * (for a signed-in owner, signing in again). `detail`: overlordd's own words, for a disclosure; null when they would add
 * nothing (a browser's spec link, an HTML page, a schema report).
 */
export type AuthTrouble = {
  readonly text: string;
  readonly signInFirst: boolean;
  readonly detail: string | null;
};

/** overlordd's refusals that call for their own advice, as `crates/overlord/src/api/routes/auth.rs` words them. */
const WRONG_TOKEN = "the enrollment token is missing or wrong";
const STALE_LOGIN = "log in again before adding a passkey";
const ORIGIN = "origin mismatch";
const UNKNOWN_PASSKEY = "unknown credential";
const NO_PASSKEY = "no passkey is enrolled yet";

/** overlordd refused the setup token itself, so the token field is what to fix. */
export function isWrongToken(thrown: unknown): boolean {
  return thrown instanceof AuthRefused && thrown.message === WRONG_TOKEN;
}

/** overlordd refused an add for want of a session: the workspace already has a passkey. */
export function isEnrolledRefusal(thrown: unknown): boolean {
  return thrown instanceof AuthRefused && thrown.status === 401;
}

/**
 * Which passkey step failed: signing in; signing in with the passkey this page just saved; creating the first
 * passkey (signed out, with the setup token); adding another (signed in).
 */
type Step = "sign-in" | "first-sign-in" | "enroll" | "add";

/** Advice with no server words behind it. */
function plain(text: string, signInFirst = false): AuthTrouble {
  return { detail: null, signInFirst, text };
}

/** The browser's own refusal, by its `DOMException` name; its message (often a spec link) is never shown. */
function browserTrouble(name: string, step: Step): AuthTrouble {
  switch (name) {
    case "NotAllowedError":
    case "AbortError":
      if (step === "sign-in") {
        return plain(
          "No passkey was used: the prompt was closed or timed out. Try again, or use a device that holds your passkey.",
        );
      }
      if (step === "first-sign-in") {
        return plain(
          "No passkey was used: the prompt was closed or timed out. Your new passkey is saved here, so sign in with it again.",
        );
      }
      return plain("No passkey was created: the prompt was closed or timed out. Try again.");
    case "InvalidStateError":
      return step === "add"
        ? plain(
            "This device already holds one of your passkeys. To add another device, choose a phone nearby when your browser asks.",
          )
        : plain("This device already holds one of your passkeys. Sign in with it instead.", true);
    case "NotSupportedError":
      return plain(
        "This browser can't use passkeys here. Open this page in a recent Safari, Chrome or Firefox.",
      );
    case "SecurityError":
      return plain(
        "The browser won't use passkeys at this address. Open the app from the Mac app, or at the address it opens.",
      );
    default:
      return plain("The browser stopped the passkey prompt. Try again.");
  }
}

/** What overlordd's refusal asks of the owner: by status first, then by the refusals that have their own remedy. */
function refusalAdvice(refused: AuthRefused, step: Step): Omit<AuthTrouble, "detail"> {
  const workspace = word(NO_VOCAB, "workspace");
  if (refused.status === 0 || (refused.status >= 502 && refused.status <= 504)) {
    return {
      signInFirst: false,
      text: `The ${workspace} isn't answering. Check that it is running on your Mac, then try again.`,
    };
  }
  if (refused.status >= 500) {
    return {
      signInFirst: false,
      text: `The ${workspace} hit an error. Try again; if it repeats, restart it from the Mac app.`,
    };
  }
  if (refused.status === 429) {
    return { signInFirst: false, text: "Too many attempts. Wait a minute, then try again." };
  }
  if (step === "enroll" && refused.status === 401) {
    return {
      signInFirst: true,
      text: `This ${workspace} already has a passkey. Sign in with it first, then add another here.`,
    };
  }
  const known: Record<string, Omit<AuthTrouble, "detail">> = {
    [ORIGIN]: {
      signInFirst: false,
      text: `This address isn't one the ${workspace} accepts. Open the app from the Mac app instead.`,
    },
    [STALE_LOGIN]: {
      signInFirst: true,
      text: "Adding a passkey needs a sign-in from the last five minutes. Sign in again to continue.",
    },
    [NO_PASSKEY]: {
      signInFirst: false,
      text: `This ${workspace} has no passkey yet. Create the first one with the setup token from the Mac app.`,
    },
    [UNKNOWN_PASSKEY]: {
      signInFirst: false,
      text: "That passkey isn't registered here. Try another passkey, or add this one from a signed-in device.",
    },
    [WRONG_TOKEN]: {
      signInFirst: false,
      text: "That setup token doesn't match. Quit and reopen the Mac app: it opens this page with the right one.",
    },
  };
  return (
    known[refused.message] ?? {
      signInFirst: false,
      text:
        refused.status === 400
          ? "The passkey step took too long or was interrupted. Try again."
          : "The passkey wasn't accepted. Try again.",
    }
  );
}

/** A 2xx this page could not read: whether the passkey may be saved decides the advice. */
function unreadableTrouble(unreadable: AuthUnreadable, step: Step): AuthTrouble {
  const workspace = word(NO_VOCAB, "workspace");
  if (!unreadable.mayHaveSaved) {
    return plain(
      `The ${workspace} answered in a way this page doesn't understand. Reload the page, then try again.`,
    );
  }
  return step === "add"
    ? plain(
        `The ${workspace}'s answer didn't come through as expected, so the passkey may be saved. Check Passkeys in Settings before adding another.`,
      )
    : plain(
        `The ${workspace}'s answer didn't come through as expected, so your passkey may be saved. Sign in with it before creating another.`,
        true,
      );
}

/** What went wrong in `step` and what to do next. */
export function explainAuth(thrown: unknown, step: Step): AuthTrouble {
  if (isPlatformRefusal(thrown)) {
    return browserTrouble(thrown.name, step);
  }
  if (thrown instanceof WebauthnError) {
    return plain("The browser returned no usable passkey. Try again.");
  }
  if (thrown instanceof AuthUnreadable) {
    return unreadableTrouble(thrown, step);
  }
  if (thrown instanceof AuthUnsendable) {
    return plain(
      `This page couldn't send your browser's passkey answer, so nothing reached the ${word(NO_VOCAB, "workspace")}. Reload the page and try again; if it repeats, try another browser or passkey app.`,
    );
  }
  if (!(thrown instanceof AuthRefused)) {
    return plain("Something went wrong. Try again.");
  }
  // An HTML error page is markup, not words.
  const detail = thrown.message.startsWith("<") ? null : thrown.message;
  return { ...refusalAdvice(thrown, step), detail };
}
