import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { storedSetting } from "./storedSetting";

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

it("hands back one snapshot per stored value, parsed again only when a key changes", () => {
  const parse = vi.fn(([a, b]: readonly (string | null)[]) => ({ a, b }));
  const setting = storedSetting(["a", "b"], parse);
  const first = setting.now();
  expect(first).toEqual({ a: null, b: null });
  expect(setting.now()).toBe(first);
  localStorage.setItem("b", "2");
  const second = setting.now();
  expect(second).toEqual({ a: null, b: "2" });
  expect(second).not.toBe(first);
  expect(setting.now()).toBe(second);
  expect(parse).toHaveBeenCalledTimes(2);
});

it("tells its listeners of a kept write, and of nothing a refused write left as it was", () => {
  const setting = storedSetting(["k"], ([raw]) => raw);
  const heard = vi.fn();
  setting.subscribe(heard);
  expect(setting.write("k", "v")).toBe(true);
  expect(setting.now()).toBe("v");
  expect(heard).toHaveBeenCalledTimes(1);
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("full");
  });
  expect(setting.write("k", "w")).toBe(false);
  expect(setting.now()).toBe("v");
  expect(heard).toHaveBeenCalledTimes(1);
});

it("draws once per store: now, on each change and on another tab's change", () => {
  const setting = storedSetting(["drawn"], ([raw]) => raw);
  const draw = vi.fn();
  const again = vi.fn();
  expect(setting.drawOnce(draw)).toBe(true);
  expect(draw).toHaveBeenCalledTimes(1);
  expect(setting.drawOnce(again)).toBe(false);
  expect(again).not.toHaveBeenCalled();
  setting.write("drawn", "v");
  window.dispatchEvent(new StorageEvent("storage", { key: "drawn" }));
  expect(draw).toHaveBeenCalledTimes(3);
  expect(again).not.toHaveBeenCalled();
});

it("hears another tab's change of its own keys once it follows them", () => {
  const setting = storedSetting(["mine"], ([raw]) => raw);
  const heard = vi.fn();
  setting.subscribe(heard);
  window.dispatchEvent(new StorageEvent("storage", { key: "mine" }));
  expect(heard).not.toHaveBeenCalled();
  setting.followOtherTabs();
  window.dispatchEvent(new StorageEvent("storage", { key: "other" }));
  expect(heard).not.toHaveBeenCalled();
  window.dispatchEvent(new StorageEvent("storage", { key: "mine" }));
  window.dispatchEvent(new StorageEvent("storage", { key: null }));
  expect(heard).toHaveBeenCalledTimes(2);
});
