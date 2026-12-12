// @vitest-environment jsdom
import type * as AuthModule from "@overlord/api/auth";
import {
  AuthRefused,
  AuthUnreadable,
  AuthUnsendable,
  loginOptions,
  signIn,
} from "@overlord/api/auth";
import type { LoginOptions } from "@overlord/api/client/types.gen";
import { WebauthnError } from "@overlord/api/platform";
import { QueryClient } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useConditionalSignIn } from "./hooks";

vi.mock("@overlord/api/auth", async (original) => ({
  ...(await original<typeof AuthModule>()),
  loginOptions: vi.fn(),
  signIn: vi.fn(),
}));

const CHALLENGE: LoginOptions = {
  allowCredentials: [],
  challenge: "Q0g",
  rpId: "workspace.example",
  timeout: 60000,
  userVerification: "required",
};

beforeEach(() => {
  vi.mocked(loginOptions).mockResolvedValue(CHALLENGE);
});

afterEach(() => {
  vi.useRealTimers();
});

/** The autofill armed, its `signIn` failing with `thrown` once the challenge is in hand (or pending when none). */
async function armed(thrown?: unknown) {
  vi.mocked(signIn).mockImplementation(() =>
    thrown === undefined ? new Promise<void>(() => undefined) : Promise.reject(thrown),
  );
  const queryClient = new QueryClient();
  const hook = renderHook(() =>
    useConditionalSignIn(
      queryClient,
      true,
      () => undefined,
      async () => true,
    ),
  );
  await waitFor(() => expect(signIn).toHaveBeenCalledOnce());
  // Let the failure reach the hook's triage before the test looks.
  await act(() => new Promise((resolve) => setTimeout(resolve, 0)));
  return hook;
}

describe("useConditionalSignIn", () => {
  it("hands the click the challenge it fetched while it is under four minutes old, and none after", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true, toFake: ["Date"] });
    const fresh = await armed();
    await expect(fresh.result.current.take()).resolves.toEqual(CHALLENGE);
    fresh.unmount();
    vi.mocked(signIn).mockClear();
    const stale = await armed();
    vi.setSystemTime(Date.now() + 4 * 60_000);
    expect(stale.result.current.take()).toBeUndefined();
  });

  it("spends the challenge on a refusal from overlordd and reports it as trouble", async () => {
    const refused = new AuthRefused(401, "unknown credential");
    const { result } = await armed(refused);
    await waitFor(() => expect(result.current.trouble).toBe(refused));
    expect(result.current.take()).toBeUndefined();
  });

  it("spends the challenge on an answer it cannot read and reports it", async () => {
    const unreadable = new AuthUnreadable(false);
    const { result } = await armed(unreadable);
    await waitFor(() => expect(result.current.trouble).toBe(unreadable));
    expect(result.current.take()).toBeUndefined();
  });

  it("reports a passkey answer it could not send and keeps the challenge, which no login spent", async () => {
    const unsendable = new AuthUnsendable("credential.response: missing");
    const { result } = await armed(unsendable);
    await waitFor(() => expect(result.current.trouble).toBe(unsendable));
    await expect(result.current.take()).resolves.toEqual(CHALLENGE);
  });

  it.each([
    ["a closed prompt", new DOMException("", "NotAllowedError")],
    ["a browser with no passkey", new WebauthnError("no passkey answered")],
  ])("keeps the challenge for the click after %s, and reports nothing", async (_, thrown) => {
    const { result } = await armed(thrown);
    await expect(result.current.take()).resolves.toEqual(CHALLENGE);
    expect(result.current.trouble).toBeNull();
  });

  it("clears its trouble when re-armed", async () => {
    const { result } = await armed(new AuthRefused(401, "unknown credential"));
    await waitFor(() => expect(result.current.trouble).not.toBeNull());
    act(() => result.current.rearm());
    await waitFor(() => expect(result.current.trouble).toBeNull());
  });
});
