import { AuthRefused } from "@overlord/api/auth";
import { describe, expect, it } from "vitest";
import { explainAuth, explainSlug } from "./trouble";

describe("explainSlug", () => {
  it("gives each callback refusal its own remedy", () => {
    expect(explainSlug("expired").text).toMatch(/took too long or was already used/u);
    expect(explainSlug("not-allowed").text).toMatch(/isn't allowed to sign in/u);
    expect(explainSlug("exchange").text).toMatch(/Google didn't confirm/u);
    expect(explainSlug("disabled").text).toMatch(/No Google account is allowed/u);
    expect(explainSlug("unconfigured").text).toMatch(/no client configured yet/u);
  });

  it("still advises a slug this build does not know, showing none of the address's words", () => {
    expect(explainSlug("<script>")).toEqual({
      detail: null,
      text: "The sign-in didn't complete. Sign in with Google again.",
    });
  });
});

describe("explainAuth", () => {
  it("tells a workspace that isn't answering from one that answered with an error, hiding an HTML body", () => {
    expect(explainAuth(new AuthRefused(0, "Failed to fetch")).text).toMatch(/isn't answering/u);
    expect(explainAuth(new AuthRefused(503, "store down")).text).toMatch(/isn't answering/u);
    const failed = explainAuth(new AuthRefused(500, "<html>boom</html>"));
    expect(failed.text).toMatch(/hit an error/u);
    expect(failed.detail).toBeNull();
    expect(explainAuth(new AuthRefused(429, "too many logins")).text).toMatch(
      /^Too many attempts/u,
    );
  });

  it("sends a pasted address overlordd could not read back to the copy, keeping its words", () => {
    expect(explainAuth(new AuthRefused(400, "no code in the address"))).toEqual({
      detail: "no code in the address",
      text: expect.stringMatching(/Copy the whole address/u),
    });
  });

  it("advises a paste refused with a callback's slug as the callback's refusal", () => {
    expect(explainAuth(new AuthRefused(403, "not-allowed"))).toEqual(explainSlug("not-allowed"));
  });

  it("sends an address overlordd refuses to the Mac app", () => {
    expect(explainAuth(new AuthRefused(403, "origin mismatch")).text).toMatch(/Mac app/u);
  });
});
