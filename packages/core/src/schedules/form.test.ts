import { explained } from "@overlord/api/testing/schedules";
import { describe, expect, it } from "vitest";
import { draftOf, inputOf, saveBlocker } from "./form";

const FILLED = {
  ...draftOf(null),
  prompt: "Do it.",
  title: "Digest",
  when: "every weekday at 9am",
};
const PREVIEW = {
  explain: explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
  text: FILLED.when,
};

describe("the schedule form's Save", () => {
  it("is off until the preview reads the text as it stands", () => {
    expect(saveBlocker(FILLED, null)).toMatch(/Explain/u);
    expect(saveBlocker(FILLED, PREVIEW)).toBeNull();
    expect(saveBlocker({ ...FILLED, when: "every weekday at 8am" }, PREVIEW)).toMatch(/Explain/u);
  });

  it("ignores the spaces around the text when it compares it with the preview", () => {
    expect(saveBlocker({ ...FILLED, when: `  ${FILLED.when} ` }, PREVIEW)).toBeNull();
  });

  it("asks for a title, a time and a prompt first, in the order of the form", () => {
    expect(saveBlocker({ ...FILLED, title: " " }, PREVIEW)).toMatch(/title/u);
    expect(saveBlocker({ ...FILLED, when: "" }, PREVIEW)).toMatch(/when/u);
    expect(saveBlocker({ ...FILLED, prompt: "\n" }, PREVIEW)).toMatch(/prompt/u);
    expect(saveBlocker({ ...FILLED, title: "x".repeat(81) }, PREVIEW)).toMatch(/80/u);
  });

  it("sends the cron overlordd read, never the words", () => {
    expect(inputOf({ ...FILLED, title: " Digest " }, PREVIEW)).toEqual({
      enabled: true,
      model: null,
      profile: "worker",
      prompt: "Do it.",
      repo: null,
      schedule: "0 9 * * 1-5",
      title: "Digest",
    });
  });

  it("sends a blank repository as none, the workspace's, and a named one trimmed", () => {
    expect(inputOf({ ...FILLED, repo: "  " }, PREVIEW).repo).toBeNull();
    expect(inputOf({ ...FILLED, repo: " acme/app " }, PREVIEW).repo).toBe("acme/app");
    expect(draftOf(null).repo).toBe("");
  });
});
