/**
 * The two WebAuthn ceremonies on the platform's JSON API: `/api/auth/{register,login}/options` answer the standard
 * options JSON, `PublicKeyCredential.parse…FromJSON` turns it into what the browser's prompt takes, and the
 * credential's `toJSON()` is what `/api/auth/{register,login}` verify (with webauthn-rs, server side). Nothing here
 * encodes a byte. The browser's answer is narrowed, never asserted.
 */
import type { LoginOptions } from "@overlord/api/client/types.gen";
import { WebauthnError } from "@overlord/api/platform";

/**
 * A browser without the JSON API (before Safari 18.4, Chrome 129, Firefox 119), or without `Intl.DurationFormat` the
 * app's times are written with (before Firefox 136), refuses as the platform does when it cannot use passkeys at all,
 * so the page's advice is to change browsers, not to try again.
 */
function requireSupport(): void {
  if (
    typeof Intl.DurationFormat !== "function" ||
    typeof PublicKeyCredential === "undefined" ||
    typeof PublicKeyCredential.parseCreationOptionsFromJSON !== "function" ||
    typeof PublicKeyCredential.parseRequestOptionsFromJSON !== "function" ||
    typeof PublicKeyCredential.prototype.toJSON !== "function"
  ) {
    throw new DOMException(
      "this browser has no WebAuthn JSON API or no Intl.DurationFormat",
      "NotSupportedError",
    );
  }
}

/** The registration ceremony; `signal` cancels the prompt. */
export async function createCredential(
  options: PublicKeyCredentialCreationOptionsJSON,
  request: { readonly signal?: AbortSignal } = {},
): Promise<RegistrationResponseJSON> {
  requireSupport();
  const credential = await navigator.credentials.create({
    publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options),
    ...request,
  });
  if (!(credential instanceof PublicKeyCredential)) {
    throw new WebauthnError("the browser made no passkey");
  }
  const json = credential.toJSON();
  if (!("attestationObject" in json.response)) {
    throw new WebauthnError("the browser answered with no attestation");
  }
  return { ...json, response: json.response };
}

/** The login ceremony. `signal` cancels the prompt; `mediation: "conditional"` offers passkeys in autofill. */
export async function getCredential(
  options: LoginOptions,
  request: {
    readonly signal?: AbortSignal;
    readonly mediation?: CredentialMediationRequirement;
  } = {},
): Promise<AuthenticationResponseJSON> {
  requireSupport();
  // `uvm`, the one extension the login asks for, is no member of the DOM's JSON type: no browser acts on it
  // (the authenticator reports how it verified the user whether asked or not), so it is not forwarded.
  const { extensions: _uvm, ...publicKey } = options;
  const credential = await navigator.credentials.get({
    publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(publicKey),
    ...request,
  });
  if (!(credential instanceof PublicKeyCredential)) {
    throw new WebauthnError("no passkey answered");
  }
  const json = credential.toJSON();
  if (!("signature" in json.response)) {
    throw new WebauthnError("the browser answered with no assertion");
  }
  return { ...json, response: json.response };
}

/** Whether the browser can offer passkeys in a field's autofill. */
export async function conditionalAvailable(): Promise<boolean> {
  if (typeof PublicKeyCredential === "undefined") {
    return false;
  }
  try {
    return (await PublicKeyCredential.isConditionalMediationAvailable?.()) === true;
  } catch {
    return false;
  }
}
