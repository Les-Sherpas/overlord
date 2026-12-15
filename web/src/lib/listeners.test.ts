import { describe, expect, it, vi } from "vitest";
import { createListeners } from "./listeners";

describe("createListeners", () => {
  it("calls every subscribed listener until it unsubscribes", () => {
    const { notify, subscribe } = createListeners();
    const first = vi.fn();
    const second = vi.fn();
    const dropFirst = subscribe(first);
    subscribe(second);
    notify();
    dropFirst();
    notify();
    expect(first).toHaveBeenCalledOnce();
    expect(second).toHaveBeenCalledTimes(2);
  });

  it("keeps each store's listeners apart", () => {
    const a = createListeners();
    const b = createListeners();
    const heard = vi.fn();
    a.subscribe(heard);
    b.notify();
    expect(heard).not.toHaveBeenCalled();
  });
});
