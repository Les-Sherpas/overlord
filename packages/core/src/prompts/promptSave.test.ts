import type { PromptChange } from "@overlord/api/prompts/roles";
import { blastOf } from "@overlord/api/testing/roles";
import { describe, expect, it } from "vitest";
import { staleChange } from "./promptSave";

/** A preview of an edit of the worker part, which overlordd reads at `revision`. */
const at = (revision: number) => ({
  ...blastOf("worker", "ask"),
  confirm: { revision, roles: ["worker" as const] },
});

const edit: PromptChange = {
  change: { op: "editRule", rule: "ask", text: "Decide." },
  on: "part",
  part: "worker",
};

describe("a change built over what moved since", () => {
  it("refuses a part's draft checked at one revision when the preview reads another", () => {
    expect(staleChange(edit, at(3), 3)).toBeNull();
    expect(staleChange(edit, at(4), 3)).toBe(
      "This part changed since it was read (revision 3, now 4). It is read again: save once more.",
    );
  });

  it("lets a part's change with no draft behind it through at any revision", () => {
    expect(staleChange(edit, at(9), null)).toBeNull();
  });

  it("refuses a role's stack built over another revision than the preview's", () => {
    const stack: PromptChange = { includes: [], on: "stack", revision: 0, role: "worker" };
    expect(staleChange(stack, at(0), null)).toBeNull();
    expect(staleChange(stack, at(2), null)).toMatch(
      /^This role's stack changed since it was read \(revision 0, now 2\)/u,
    );
  });
});
