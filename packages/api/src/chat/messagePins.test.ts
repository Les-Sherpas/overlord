import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { serve } from "../testing/fakeOverlordd";
import { messagePinsQuery, pinMessage, unpinMessage } from "./messagePins";

const PIN = {
  author: "user",
  entry_key: "k1",
  id: "mp-1",
  lens_id: null,
  pinned_ts: 1,
  said_ts: 1,
  session: "work",
  text: "one",
};

describe("message pins", () => {
  it("reads the workspace's pins and writes a pin and its removal to the project's route", async () => {
    const calls = serve({
      "GET /api/message-pins": () => [PIN],
      "POST /api/message-pins": () => PIN,
      "POST /api/message-pins/:id/unpin": () => ({ removed: true }),
    });
    const client = new QueryClient();
    expect(await client.fetchQuery(messagePinsQuery("/p"))).toEqual([PIN]);
    await pinMessage("/p", { author: "user", entry_key: "k1", session: "work", text: "one" });
    expect(await unpinMessage("/p", "mp-1")).toMatchObject({ data: { removed: true } });
    expect(calls.map((c) => `${c.method} ${c.path}`)).toEqual([
      "GET /api/message-pins",
      "POST /api/message-pins",
      "POST /api/message-pins/mp-1/unpin",
    ]);
    expect(calls[0]?.query).toMatchObject({ project: "/p" });
  });
});
