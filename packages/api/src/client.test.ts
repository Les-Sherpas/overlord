import { QueryClient } from "@tanstack/react-query";
import { beforeAll, describe, expect, it } from "vitest";
import { configureApi } from "./client";
import { getApiWorkspaces } from "./client/sdk.gen";
import { isClientError, messageOf } from "./errors";
import { serve } from "./testing/fakeOverlordd";
import { testPlatform } from "./testing/platform";

beforeAll(() => {
  configureApi(testPlatform(), new QueryClient());
});

/** What `getApiWorkspaces` throws when overlordd answers `response`. */
async function thrownFor(response: Response): Promise<unknown> {
  serve({ "GET /api/workspaces": () => response });
  return getApiWorkspaces({ throwOnError: true }).then(
    () => expect.fail("the request succeeded"),
    (thrown: unknown) => thrown,
  );
}

describe("a refused request", () => {
  it("is a client error whatever its body, its message the body's own words", async () => {
    const json = await thrownFor(Response.json({ error: "no such task" }, { status: 404 }));
    expect([isClientError(json), messageOf(json)]).toEqual([true, "no such task"]);
    const text = await thrownFor(new Response("bad request", { status: 400 }));
    expect([isClientError(text), messageOf(text)]).toEqual([true, "bad request"]);
    expect(isClientError(await thrownFor(new Response(null, { status: 409 })))).toBe(true);
  });

  it("is no client error when overlordd itself failed", async () => {
    const failed = await thrownFor(new Response("store down", { status: 503 }));
    expect([isClientError(failed), messageOf(failed)]).toEqual([false, "store down"]);
  });
});
