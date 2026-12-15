import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { usePersistedFlag, useStoredList, useStoredSizes } from "./storage";

beforeEach(() => {
  localStorage.clear();
});

describe("the stored hooks", () => {
  it("read the new key's value when the key changes", () => {
    localStorage.setItem("list-a", JSON.stringify(["a"]));
    localStorage.setItem("list-b", JSON.stringify(["b"]));
    const list = renderHook(({ key }) => useStoredList(key, []), {
      initialProps: { key: "list-a" },
    });
    expect(list.result.current[0]).toEqual(["a"]);
    list.rerender({ key: "list-b" });
    expect(list.result.current[0]).toEqual(["b"]);

    localStorage.setItem("sizes-b", JSON.stringify({ x: 2 }));
    const sizes = renderHook(({ key }) => useStoredSizes(key), {
      initialProps: { key: "sizes-a" },
    });
    expect(sizes.result.current[0]).toEqual({});
    sizes.rerender({ key: "sizes-b" });
    expect(sizes.result.current[0]).toEqual({ x: 2 });

    localStorage.setItem("flag-b", "1");
    const flag = renderHook(({ key }: { key: string | null }) => usePersistedFlag(key), {
      initialProps: { key: "flag-a" as string | null },
    });
    expect(flag.result.current[0]).toBe(false);
    flag.rerender({ key: "flag-b" });
    expect(flag.result.current[0]).toBe(true);
    flag.rerender({ key: null });
    expect(flag.result.current[0]).toBe(false);
  });

  it("hold a set value and store it under the current key", () => {
    const list = renderHook(() => useStoredList("list", ["x"]));
    expect(list.result.current[0]).toEqual(["x"]);
    act(() => list.result.current[1](["y"]));
    expect(list.result.current[0]).toEqual(["y"]);
    expect(localStorage.getItem("list")).toBe('["y"]');

    const sizes = renderHook(() => useStoredSizes("sizes"));
    act(() => sizes.result.current[1]({ a: 1 }, false));
    expect(sizes.result.current[0]).toEqual({ a: 1 });
    expect(localStorage.getItem("sizes")).toBeNull();
    act(() => sizes.result.current[1]({}));
    expect(localStorage.getItem("sizes")).toBeNull();

    const flag = renderHook(() => usePersistedFlag("flag", true));
    expect(flag.result.current[0]).toBe(true);
    const setter = flag.result.current[1];
    act(() => setter(false));
    expect(flag.result.current[0]).toBe(false);
    expect(localStorage.getItem("flag")).toBe("0");
    expect(flag.result.current[1]).toBe(setter);
  });
});
