import { describe, expect, it } from "vitest";
import { isModelSelectionAvailable, modelName, splitModelSelection } from "./models";

describe("a catalog model selection", () => {
  const model = "direct/example";
  const literal = `${model}:high`;
  const listed = [model, literal, "direct/fixed"];
  const efforts = { [model]: ["persistent", "off"], [literal]: [], "direct/fixed": [] };

  it("checks literal ids before considering effort suffixes", () => {
    expect(splitModelSelection(literal, listed)).toEqual({ model: literal, effort: null });
    expect(isModelSelectionAvailable(literal, listed, efforts)).toBe(true);
  });

  it.each([
    ["direct/example:persistent", true],
    ["direct/example:medium", false],
    ["direct/fixed", true],
    ["direct/fixed:off", false],
    ["direct/removed:persistent", false],
  ])("validates %s against its exact model's capabilities", (selector, available) => {
    expect(isModelSelectionAvailable(selector, listed, efforts)).toBe(available);
  });
});

describe("a model's name", () => {
  it("reads a person's name off the id's last part, its provider and level left out", () => {
    expect(
      [
        "anthropic/claude-haiku-4-5",
        "openrouter/anthropic/claude-opus-5.5:med",
        "openai/gpt-4o-mini",
        "deepseek/deepseek-v4-pro-0813:high",
        "google/gemini-2.5-flash",
        "apple/on-device",
      ].map(modelName),
    ).toEqual([
      "Claude Haiku 4.5",
      "Claude Opus 5.5",
      "GPT 4o Mini",
      "Deepseek V4 Pro 0813",
      "Gemini 2.5 Flash",
      "On Device",
    ]);
  });

  it("names the ids setup lists the same way: an alias, a level, a date", () => {
    expect(
      [
        "openrouter/~anthropic/claude-opus-latest",
        "anthropic/claude-opus-4-5:high",
        "openai/gpt-5-mini-latest",
        "anthropic/claude-3-5-sonnet-20241022",
      ].map(modelName),
    ).toEqual([
      "Claude Opus Latest",
      "Claude Opus 4.5",
      "GPT 5 Mini Latest",
      "Claude 3.5 Sonnet 20241022",
    ]);
  });
});
