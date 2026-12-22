// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, it } from "vitest";
import { type ServerSelection, useRowSelection } from "./selection";

type Page = { readonly ids: readonly string[]; readonly server: ServerSelection };
const FIRST: Page = { ids: ["a", "b"], server: { ready: true, scope: "original", total: 4 } };
const NEXT: Page = { ids: ["c", "d"], server: FIRST.server };

function watch() {
  const hook = renderHook(({ ids, server }: Page) => useRowSelection(ids, server), {
    initialProps: FIRST,
  });
  act(() => hook.result.current.pickAll(true));
  act(() => hook.result.current.toggleEverything());
  return hook;
}

it("retains all-matching across pages of the same view without authorizing dispatch during placeholder data", () => {
  const { rerender, result } = watch();
  const dispatch = result.current.canDispatchAll;
  expect(dispatch()).toBe(true);
  rerender({ ...FIRST, server: { ...FIRST.server, ready: false } });
  expect(dispatch()).toBe(false);
  expect(result.current.everything).toBe(false);
  rerender(NEXT);
  expect(result.current.everything).toBe(true);
  expect(result.current.chosen).toEqual(NEXT.ids);
  act(() => result.current.toggleEverything());
  expect(dispatch()).toBe(false);
  expect(result.current.chosen).toEqual(NEXT.ids);
});

it("does not resurrect a revoked matching selection when a previous view returns", () => {
  const { rerender, result } = watch();
  const previous = result.current.canDispatchAll;
  rerender({ ...FIRST, server: { ...FIRST.server, scope: "new" } });
  expect(result.current.chosen).toEqual([]);
  expect(previous()).toBe(false);
  rerender(FIRST);
  expect(result.current.chosen).toEqual([]);
  act(() => result.current.pickAll(true));
  act(() => result.current.toggleEverything());
  expect(result.current.canDispatchAll()).toBe(true);
  expect(previous()).toBe(false);
});
