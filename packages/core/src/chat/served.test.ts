import type { ServedRequest } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import { chipServed, isAutoModel } from "./served";

const request = (fields: Partial<ServedRequest>): ServedRequest => ({
  at: "2026-12-13T16:40:00.000Z",
  callerModel: "auto",
  cohort: null,
  provider: "Anthropic",
  targetEffort: "high",
  targetModel: "claude-opus-5-5",
  ...fields,
});

describe("the model chip's state", () => {
  it("knows Mimic's auto router and its variants, and nothing else", () => {
    expect(["mimic/auto", "mimic/auto-eco", "mimic/auto-max"].map(isAutoModel)).toEqual([
      true,
      true,
      true,
    ]);
    expect(
      ["mimic/claude-opus-5-5", "other/auto", "mimic/automatic", null].map(isAutoModel),
    ).toEqual([false, false, false, false]);
  });

  it("shows a chosen model as chosen, whatever Mimic served", () => {
    expect(chipServed("mimic/claude-opus-5-5", request({ targetEffort: "low" }))).toEqual({
      mode: "chosen",
      served: null,
    });
  });

  it("shows an auto session's selector until Mimic logged a request, then the model and effort that served it", () => {
    expect(chipServed("mimic/auto", null)).toEqual({ mode: "auto", served: null });
    expect(chipServed("mimic/auto", request({ targetModel: null }))).toEqual({
      mode: "auto",
      served: null,
    });
    expect(chipServed("mimic/auto-eco", request({}))).toEqual({
      mode: "auto",
      served: { effort: "high", model: "opus-5-5", provider: null },
    });
    expect(chipServed("mimic/auto", request({ provider: null, targetEffort: "low" }))).toEqual({
      mode: "auto",
      served: { effort: "low", model: "opus-5-5", provider: null },
    });
  });

  it("names the fallback provider that served an auto session's last request", () => {
    expect(
      chipServed(
        "mimic/auto",
        request({
          provider: "OpenRouter",
          targetEffort: null,
          targetModel: "deepseek/deepseek-v4.1-flash",
        }),
      ),
    ).toEqual({
      mode: "fallback",
      served: { effort: null, model: "deepseek/deepseek-v4.1-flash", provider: "OpenRouter" },
    });
  });
});
