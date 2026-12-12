/**
 * The Inbox's one request: the view as `GET /api/todos` takes it. The filters, the search and the sort are the
 * server's — the page never applies them to what it holds — so this is the contract that says so.
 */
import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import { serve } from "./testing/fakeOverlordd";
import fixture from "./testing/fixtures/snapshot.json";
import { todosPage } from "./testing/todos";
import type { TodosView } from "./todos";
import { inboxQuery, TODOS_PAGE, todosQuery } from "./todos";

const VIEW: TodosView = {
  filters: { band: ["needs", "later"], level: ["CRITICAL"] },
  q: "invoice",
  sort: [
    { desc: false, id: "level" },
    { desc: true, id: "age" },
  ],
};

describe("todosQuery", () => {
  it("sends the view's filters as comma lists, its words, and its sort keys in order", () => {
    expect(todosQuery("/p", VIEW)).toEqual({
      band: "needs,later",
      level: "CRITICAL",
      limit: TODOS_PAGE,
      project: "/p",
      q: "invoice",
      sort: "level,-age",
    });
  });

  it("leaves out an empty filter and empty words, so the request asks for the plain page", () => {
    expect(todosQuery("/p", { filters: { band: [] }, q: "", sort: [] })).toEqual({
      limit: TODOS_PAGE,
      project: "/p",
    });
  });

  it("drops a filter and a sort key the server does not answer, rather than a request it refuses", () => {
    expect(
      todosQuery("/p", {
        filters: { task: ["B"], state: ["new"] },

        q: "",
        sort: [{ desc: false, id: "task" }],
      }),
    ).toEqual({ limit: TODOS_PAGE, project: "/p", state: "new" });
  });

  it("names the page size a caller asks for, so a page is what the caller wants and no more", () => {
    expect(todosQuery("/p", { filters: {}, q: "", sort: [] }, 10)).toMatchObject({
      limit: 10,
    });
  });
});

describe("the Inbox's page", () => {
  const VIEW: TodosView = { filters: {}, q: "", sort: [] };
  const rows = (states: readonly string[]) =>
    fixture.todos.slice(0, states.length).map((t, i) => ({ ...t, state: states[i] ?? t.state }));

  it("reads a page holding a delegating todo", async () => {
    serve({
      "GET /api/todos": ({ query }) =>
        todosPage(rows(["delegating", "new"]) as never, { ...query, band: "" }),
    });
    const page = await new QueryClient().fetchQuery(inboxQuery("/p", VIEW, 1, 50));
    expect(page.items.map((t) => t.state).sort()).toEqual(["delegating", "new"]);
  });
});
