/** The Messages page's reads: the messaging sources' todos, the open bands oldest first and the closed band newest first. */
import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { MESSAGE_SOURCES, messagesQuery } from "./messages";
import { serve } from "./testing/fakeOverlordd";
import fixture from "./testing/fixtures/snapshot.json";
import { todosPage } from "./testing/todos";

describe("messagesQuery", () => {
  it("reads the open bands oldest first and the closed band newest first, over the messaging sources only", async () => {
    const calls = serve({
      "GET /api/todos": ({ query }) =>
        todosPage([fixture.todos[query.band === "closed" ? 1 : 0]] as never, {
          ...query,
          band: "",
          source: "",
        }),
    });
    const read = await new QueryClient().fetchQuery(messagesQuery("/p"));
    expect(calls.map((c) => [c.query.band, c.query.sort, c.query.source, c.query.project])).toEqual(
      expect.arrayContaining([
        ["needs,hand,later", "-age", MESSAGE_SOURCES.join(","), "/p"],
        ["closed", "age", MESSAGE_SOURCES.join(","), "/p"],
      ]),
    );
    expect(read.openTotal).toBe(1);
    expect([read.open[0]?.id, read.closed[0]?.id]).toEqual([
      fixture.todos[0]?.id,
      fixture.todos[1]?.id,
    ]);
  });
});
