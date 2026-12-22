// @vitest-environment jsdom
import { zTodo } from "@overlord/api/client/zod.gen";
import { serve } from "@overlord/api/testing/fakeOverlordd";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import { NO_VOCAB } from "@overlord/api/vocab";
import { renderHook } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { expect, it, vi } from "vitest";
import type { Act } from "../panel/actions";
import { Ctx } from "../panel/context";
import { useBulkTodoActions } from "./bulk";
import { INBOX_VIEW } from "./view";

it("does not look up or change matching todos when dispatch is disallowed", async () => {
  const todo = zTodo.parse(fixture.todos[0]);
  const { id, level, postponed_until } = todo;
  const calls = serve({
    "GET /api/todos/ids": () => [{ id, level, postponed_until, state: "new" }],
    "POST /api/todos/bulk": () => ({
      results: [{ id, ok: true, todo: { ...todo, state: "done" } }],
    }),
  });
  let pending: Promise<unknown> | undefined;
  const dispatch = vi.fn((action: Act) => {
    pending = action.run();
  });
  const clear = vi.fn();
  let authorized = true;
  const wrapper = ({ children }: { readonly children: ReactNode }) =>
    createElement(Ctx.Provider, {
      children,
      value: {
        act: dispatch,
        hrefOf: () => "#",
        open: vi.fn(),
        openAsk: vi.fn(),
        project: "/test/workspace",
        prompt: vi.fn(),
        vocab: NO_VOCAB,
      },
    });
  const { result } = renderHook(
    () =>
      useBulkTodoActions({
        all: { canDispatch: () => authorized, total: 3, view: INBOX_VIEW },
        clear,
        motion: undefined,
        todos: [],
      }),
    { wrapper },
  );
  const { setState } = result.current;
  authorized = false;
  setState("done");
  await pending;
  expect(calls).toEqual([]);
  expect(dispatch).not.toHaveBeenCalled();
  expect(clear).not.toHaveBeenCalled();

  authorized = true;
  setState("done");
  await pending;
  expect(calls).toEqual([
    expect.objectContaining({ method: "GET", path: "/api/todos/ids" }),
    expect.objectContaining({
      body: { action: "state", ids: [id], state: "done" },
      method: "POST",
      path: "/api/todos/bulk",
    }),
  ]);
  expect(dispatch).toHaveBeenCalledOnce();
  expect(clear).toHaveBeenCalledOnce();
});
