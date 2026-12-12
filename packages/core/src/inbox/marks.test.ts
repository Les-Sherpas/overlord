/** Marking a todo: the body a mark sends. */

import { configureApi } from "@overlord/api/client";
import { zTodos } from "@overlord/api/client/zod.gen";
import { type Call, serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { testPlatform } from "@overlord/api/testing/platform";
import { QueryClient } from "@tanstack/react-query";
import { beforeAll, describe, expect, it } from "vitest";
import { markTodo } from "./marks";

beforeAll(() => {
  configureApi(testPlatform(), new QueryClient());
});

const [TODO] = zTodos.parse(fixture.todos);

function calls(): Call[] {
  return serve({ "POST /api/todos/:id/state": () => TODO });
}

describe("markTodo", () => {
  it("sends the reason with the state when it has one", async () => {
    const sent = calls();
    await markTodo({ id: "F" }, { note: "which figures?", state: "ask" }, "/p", {}).run();
    expect(sent.map((c) => [c.path, c.body, c.query])).toEqual([
      ["/api/todos/F/state", { note: "which figures?", state: "ask" }, { project: "/p" }],
    ]);
  });

  it("sends the state alone when it has no reason", async () => {
    const sent = calls();
    await markTodo({ id: "F" }, { state: "done" }, "/p", {}).run();
    expect(sent.map((c) => c.body)).toEqual([{ state: "done" }]);
  });
});
