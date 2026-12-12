import { WebauthnError } from "@overlord/api/platform";
import { afterEach, expect, test, vi } from "vitest";
import { createCredential, getCredential } from "./webauthn";

const attestation = {
  attestationObject: "AQID",
  authenticatorData: "Bwg",
  clientDataJSON: "BAUG",
  publicKeyAlgorithm: -7,
  transports: ["internal"],
};
const assertion = { authenticatorData: "Bwg", clientDataJSON: "BAUG", signature: "CQ" };

/** A browser whose prompt answers with a credential whose `toJSON()` holds `response`, and reads the options it got. */
function browserAnswering(response: object) {
  class FakeCredential {
    static parseCreationOptionsFromJSON = vi.fn((json: unknown) => ({ parsed: json }));
    static parseRequestOptionsFromJSON = vi.fn((json: unknown) => ({ parsed: json }));
    toJSON() {
      return { clientExtensionResults: {}, id: "aWQ", rawId: "aWQ", response, type: "public-key" };
    }
  }
  const prompt = vi.fn(async () => new FakeCredential());
  vi.stubGlobal("PublicKeyCredential", FakeCredential);
  vi.stubGlobal("navigator", { credentials: { create: prompt, get: prompt } });
  return prompt;
}

afterEach(() => {
  vi.unstubAllGlobals();
});

const login = {
  allowCredentials: [{ id: "a2V5", type: "public-key" as const }],
  challenge: "Q0g",
  rpId: "workspace.example",
  userVerification: "required" as const,
};

const creation = {
  challenge: "Q0hBTExFTkdF",
  pubKeyCredParams: [{ alg: -7, type: "public-key" as const }],
  rp: { id: "workspace.example", name: "overlord" },
  user: { displayName: "octocat", id: "b2N0b2NhdA", name: "octocat" },
};

test("a registration hands the browser the parsed options and answers its credential's toJSON", async () => {
  const prompt = browserAnswering(attestation);
  const signal = new AbortController().signal;
  const json = await createCredential(creation, { signal });
  expect(prompt).toHaveBeenCalledWith({ publicKey: { parsed: creation }, signal });
  expect(json.response.attestationObject).toBe("AQID");
  expect(json.rawId).toBe("aWQ");
});

test("a ceremony answered with the other ceremony's credential is the browser's failure, not a body", async () => {
  browserAnswering(assertion);
  await expect(createCredential(creation)).rejects.toBeInstanceOf(WebauthnError);
  browserAnswering(attestation);
  await expect(getCredential(login)).rejects.toBeInstanceOf(WebauthnError);
});

test("a browser without the JSON API refuses as one that cannot use passkeys", async () => {
  vi.stubGlobal("PublicKeyCredential", class {});
  const refused = createCredential(creation);
  await expect(refused).rejects.toBeInstanceOf(DOMException);
  await expect(refused).rejects.toMatchObject({ name: "NotSupportedError" });
});

test("a browser without Intl.DurationFormat refuses before any prompt, as one that cannot use passkeys", async () => {
  const prompt = browserAnswering(attestation);
  vi.stubGlobal("Intl", Object.assign(Object.create(Intl), { DurationFormat: undefined }));
  await expect(createCredential(creation)).rejects.toMatchObject({ name: "NotSupportedError" });
  await expect(getCredential(login)).rejects.toMatchObject({
    name: "NotSupportedError",
  });
  expect(prompt).not.toHaveBeenCalled();
});

test("a login passes the mediation through and answers the assertion", async () => {
  const prompt = browserAnswering(assertion);
  const json = await getCredential(
    { ...login, extensions: { uvm: true } },
    { mediation: "conditional" },
  );
  expect(prompt).toHaveBeenCalledWith({ mediation: "conditional", publicKey: { parsed: login } });
  expect(json.response.signature).toBe("CQ");
});
