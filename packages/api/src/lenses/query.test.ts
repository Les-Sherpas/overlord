import { QueryClient } from "@tanstack/react-query";
import { expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { lensQuery } from "./query";

it("distinguishes a missing lens from a lens the server failed to read", async () => {
  const unavailable = { error: "temporarily unavailable" };
  serve({
    "GET /api/lenses/missing": () => Response.json({ error: "no such lens" }, { status: 404 }),
    "GET /api/lenses/unavailable": () => Response.json(unavailable, { status: 503 }),
  });
  const client = new QueryClient();
  await expect(client.fetchQuery(lensQuery("/w", "missing"))).resolves.toBeNull();
  await expect(client.fetchQuery(lensQuery("/w", "unavailable"))).rejects.toEqual(unavailable);
});
