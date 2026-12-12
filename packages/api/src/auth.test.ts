import { QueryClient } from "@tanstack/react-query";
import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { AuthUnreadable, AuthUnsendable, register, signIn } from "./auth";
import { configureApi } from "./client";
import { setPlatform } from "./platform";
import { serve } from "./testing/fakeOverlordd";
import { testPlatform } from "./testing/platform";

/** A browser answer that leaves out `rawId`, which the contract requires. */
const CREDENTIAL = {
  id: "aWQ",
  response: { authenticatorData: "Bwg", clientDataJSON: "BAUG", signature: "CQ" },
  type: "public-key",
};

beforeAll(() => {
  configureApi(testPlatform(), new QueryClient());
});

beforeEach(() => {
  setPlatform(
    testPlatform({
      passkeys: { create: async () => REGISTERED, get: async () => CREDENTIAL as never },
    }),
  );
});

describe("signIn", () => {
  it("reads a passkey answer the contract refuses as unsent, without a request", async () => {
    const fetch = vi.fn();
    vi.stubGlobal("fetch", fetch);
    const thrown = await signIn(new QueryClient(), {
      options: Promise.resolve({
        allowCredentials: [],
        challenge: "Q0g",
        rpId: "workspace.example",
        timeout: 60000,
        userVerification: "required",
      }),
    }).catch((error: unknown) => error);
    expect(thrown).toBeInstanceOf(AuthUnsendable);
    expect(fetch).not.toHaveBeenCalled();
  });
});

const REGISTERED = {
  id: "aWQ",
  rawId: "aWQ",
  response: { attestationObject: "AAE", clientDataJSON: "BAUG" },
  type: "public-key",
} as const;

describe("register", () => {
  const OPTIONS = {
    attestation: "none",
    authenticatorSelection: {
      requireResidentKey: true,
      residentKey: "required",
      userVerification: "required",
    },
    challenge: "Q0g",
    excludeCredentials: [],
    extensions: {
      credProps: true,
      credentialProtectionPolicy: "userVerificationRequired",
      enforceCredentialProtectionPolicy: false,
      uvm: true,
    },
    pubKeyCredParams: [{ alg: -7, type: "public-key" }],
    rp: { id: "workspace.test", name: "Overlord" },
    timeout: 60000,
    user: { displayName: "owner", id: "b3du", name: "owner" },
  };

  /** An overlordd answering the two requests with these bodies. */
  function stubCeremony(options: unknown, registered: unknown) {
    const enrollHeaders: (string | null)[] = [];
    serve({
      "POST /api/auth/register": ({ request }) => {
        enrollHeaders.push(request.headers.get("x-overlord-enroll"));
        return registered;
      },
      "POST /api/auth/register/options": ({ request }) => {
        enrollHeaders.push(request.headers.get("x-overlord-enroll"));
        return options;
      },
    });
    return enrollHeaders;
  }

  it("sends the setup token on both requests while signed out, and none with a session", async () => {
    const withToken = stubCeremony(OPTIONS, { id: "pk" });
    await register("tok");
    expect(withToken).toEqual(["tok", "tok"]);
    const withSession = stubCeremony(OPTIONS, { id: "pk" });
    await register(null);
    expect(withSession).toEqual([null, null]);
  });

  it("reads an unreadable answer to the final request as a passkey that may be saved", async () => {
    stubCeremony(OPTIONS, { unexpected: true });
    const thrown = await register("tok").catch((error: unknown) => error);
    expect(thrown).toBeInstanceOf(AuthUnreadable);
    expect(thrown).toMatchObject({ mayHaveSaved: true });
  });

  it("reads an unreadable answer to the options as nothing saved", async () => {
    stubCeremony({ unexpected: true }, { id: "pk" });
    const thrown = await register("tok").catch((error: unknown) => error);
    expect(thrown).toBeInstanceOf(AuthUnreadable);
    expect(thrown).toMatchObject({ mayHaveSaved: false });
  });
});
