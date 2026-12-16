import { describe, expect, it } from "vitest";
import rules from "../../../../crates/overlord-core/tests/fixtures/lead-rules.json";
import { actionCardProblem } from "./action-card";
import { formProblem } from "./ask";
import { cardProblem } from "./ticket-card";

// The rows the transcript's Rust rules and the main session's extensions are tested with: the web draws what they accept.
describe("the main session's rules, as the transcript and the extensions hold them", () => {
  it.each(rules.card)("a $kind card of $slugs", ({ kind, slugs, problem }) => {
    expect(cardProblem(kind, slugs)).toBe(problem);
  });

  it.each(rules.action_card)("an action card of $args", ({ args, problem }) => {
    expect(actionCardProblem(args)).toBe(problem);
  });

  it.each(rules.form)("the form $html", ({ html, problem }) => {
    expect(formProblem(html)).toBe(problem);
  });
});
