import { AuthRefused, AuthUnreadable, AuthUnsendable } from "@overlord/api/auth";
import { WebauthnError } from "@overlord/api/platform";
import { describe, expect, it } from "vitest";
import { explainAuth, isWrongToken } from "./trouble";

describe("explainAuth", () => {
  it("reads a passkey answer the contract refuses as unsent, never as a workspace that isn't answering", () => {
    const unsent = new AuthUnsendable("schema report");
    expect(explainAuth(unsent, "first-sign-in").text).toMatch(/nothing reached/u);
    expect(explainAuth(unsent, "first-sign-in").text).not.toMatch(/isn't answering/u);
  });

  it("reads a closed passkey prompt as no passkey used, never the browser's spec link", () => {
    const closed = new DOMException("See: https://www.w3.org/TR/webauthn-2/", "NotAllowedError");
    const trouble = explainAuth(closed, "sign-in");
    expect(trouble.text).toMatch(/^No passkey was used/u);
    expect(trouble.detail).toBeNull();
    expect(explainAuth(closed, "add").text).toMatch(/^No passkey was created/u);
  });

  it("sends an add refused for want of a session to sign in", () => {
    expect(explainAuth(new AuthRefused(401, "no session"), "enroll")).toMatchObject({
      detail: "no session",
      signInFirst: true,
    });
    expect(
      explainAuth(new AuthRefused(403, "log in again before adding a passkey"), "add").signInFirst,
    ).toBe(true);
  });

  it("tells a wrong setup token from other refusals", () => {
    const wrong = new AuthRefused(403, "the enrollment token is missing or wrong");
    expect(isWrongToken(wrong)).toBe(true);
    expect(isWrongToken(new AuthRefused(403, "origin mismatch"))).toBe(false);
    expect(explainAuth(wrong, "add")).toMatchObject({ signInFirst: false });
  });

  it("tells a workspace that isn't answering from one that answered with an error, hiding an HTML body", () => {
    expect(explainAuth(new AuthRefused(0, "Failed to fetch"), "sign-in").text).toMatch(
      /isn't answering/u,
    );
    expect(explainAuth(new AuthRefused(503, "store down"), "sign-in").text).toMatch(
      /isn't answering/u,
    );
    const failed = explainAuth(new AuthRefused(500, "<html>boom</html>"), "sign-in");
    expect(failed.text).toMatch(/hit an error/u);
    expect(failed.detail).toBeNull();
    expect(explainAuth(new AuthRefused(429, "too many logins"), "sign-in").text).toMatch(
      /^Too many attempts/u,
    );
  });

  it("after a save, reads a closed sign-in prompt as the new passkey being saved here", () => {
    const closed = new DOMException("closed", "NotAllowedError");
    expect(explainAuth(closed, "first-sign-in").text).toMatch(/saved here/u);
    expect(explainAuth(closed, "first-sign-in").text).not.toMatch(/device that holds/u);
  });

  it("reads a 2xx it cannot parse as a possible save, never as a refusal, and shows no schema report", () => {
    const saved = explainAuth(new AuthUnreadable(true), "enroll");
    expect(saved).toMatchObject({ detail: null, signInFirst: true });
    expect(saved.text).toMatch(/may be saved/u);
    expect(explainAuth(new AuthUnreadable(false), "sign-in").text).toMatch(/Reload the page/u);
  });

  it("sends a device that already holds a passkey to sign in, unless the owner is adding another device", () => {
    const held = new DOMException("", "InvalidStateError");
    expect(explainAuth(held, "add")).toMatchObject({ signInFirst: false });
    expect(explainAuth(held, "add").text).toMatch(/choose a phone nearby/u);
    expect(explainAuth(held, "enroll")).toMatchObject({ signInFirst: true });
    expect(explainAuth(held, "enroll").text).toMatch(/Sign in with it instead/u);
  });

  it("tells a browser without passkeys from an address the browser won't use them at", () => {
    expect(explainAuth(new DOMException("", "NotSupportedError"), "sign-in").text).toMatch(
      /can't use passkeys here/u,
    );
    expect(explainAuth(new DOMException("", "SecurityError"), "sign-in").text).toMatch(
      /won't use passkeys at this address/u,
    );
  });

  it("gives a browser that answered with no passkey a plain retry", () => {
    expect(explainAuth(new WebauthnError("no passkey answered"), "sign-in").text).toMatch(
      /Try again/u,
    );
  });
});
