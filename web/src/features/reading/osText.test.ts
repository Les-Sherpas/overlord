import { afterEach, describe, expect, it, vi } from "vitest";
import { stubMatchMedia } from "@/test/matchMedia";
import { osTextScale } from "./osText";

/** A WebKit that knows the `-apple-system-body` keyword, its probe drawn at `fontSize`. */
function webkit(fontSize: string): void {
  vi.stubGlobal("CSS", { supports: () => true });
  vi.spyOn(window, "getComputedStyle").mockReturnValue({ fontSize } as CSSStyleDeclaration);
}

afterEach(() => {
  expect(document.body.querySelector("span[aria-hidden]")).toBeNull();
});

describe("osTextScale", () => {
  it("is 1 in a browser without the keyword", () => {
    vi.stubGlobal("CSS", { supports: () => false });
    stubMatchMedia(true);
    expect(osTextScale()).toBe(1);
  });

  it("is 1 with no CSS object at all", () => {
    vi.stubGlobal("CSS", undefined);
    expect(osTextScale()).toBe(1);
  });

  it("is 1 on a desk, where the keyword is a fixed UI size", () => {
    webkit("13px");
    stubMatchMedia(false);
    expect(osTextScale()).toBe(1);
  });

  it("on a touch screen, scales by the keyword's size against iOS's 17 px default", () => {
    webkit("21.25px");
    stubMatchMedia(true);
    expect(osTextScale()).toBe(1.25);
  });

  it.each(["", "0px"])("on a touch screen, is 1 when the probe reads %j", (fontSize) => {
    webkit(fontSize);
    stubMatchMedia(true);
    expect(osTextScale()).toBe(1);
  });
});
