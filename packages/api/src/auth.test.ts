import { QueryClient } from "@tanstack/react-query";
import { beforeEach, describe, expect, it } from "vitest";
import { AuthRefused, googleStartUrl, meQuery, pasteCallback } from "./auth";
import { configureApi } from "./client";
import { csrfToken, dropCsrf } from "./csrf";
import { serve } from "./testing/fakeOverlordd";
import { testPlatform } from "./testing/platform";

const ME = { csrf: "csrf-new", subject: "owner@example.com" };
const CALLBACK = "http://127.0.0.1:7777/api/auth/google/callback?code=c0de&state=st&scope=openid";

let queryClient: QueryClient;

beforeEach(() => {
  queryClient = new QueryClient();
  configureApi(testPlatform(), queryClient);
  dropCsrf();
});

describe("googleStartUrl", () => {
  it("starts at the platform's overlordd, carrying the in-app redirect encoded", () => {
    expect(googleStartUrl()).toBe("http://workspace.test/api/auth/google/start");
    expect(googleStartUrl("/s/a b?x=1&y=2")).toBe(
      "http://workspace.test/api/auth/google/start?redirect=%2Fs%2Fa%20b%3Fx%3D1%26y%3D2",
    );
  });
});

describe("pasteCallback", () => {
  it("posts the pasted address, then reads the session back and adopts its CSRF token", async () => {
    const pasted: unknown[] = [];
    serve({
      "GET /api/auth/me": () => ME,
      "POST /api/auth/google/paste": ({ body }) => {
        pasted.push(body);
        return {};
      },
    });
    await pasteCallback(queryClient, CALLBACK);
    expect(pasted).toEqual([{ url: CALLBACK }]);
    expect(queryClient.getQueryData(meQuery.queryKey)).toMatchObject({ csrf: "csrf-new" });
    expect(csrfToken()).toBe("csrf-new");
  });

  it("reads a refusal as AuthRefused with overlordd's status and words, and adopts nothing", async () => {
    serve({
      "POST /api/auth/google/paste": () =>
        Response.json({ error: "not-allowed" }, { status: 403 }),
    });
    const thrown = await pasteCallback(queryClient, CALLBACK).catch((error: unknown) => error);
    expect(thrown).toBeInstanceOf(AuthRefused);
    expect(thrown).toMatchObject({ message: "not-allowed", status: 403 });
    expect(csrfToken()).toBeNull();
  });
});
