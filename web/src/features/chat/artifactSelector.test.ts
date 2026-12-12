import { artifactSource } from "@overlord/core/chat/cite";
import { expect, it } from "vitest";

const ARTIFACT = { file: "index.html", id: "art-k3j9x2qd", title: "Billing options" };

it("escapes a bracket in the selector as CSS reads it back, so the selector still resolves", () => {
  document.body.innerHTML = '<div id="a]b"><p>x</p></div>';
  const selector = artifactSource(ARTIFACT, "#a\\]b > p").selector;
  expect(selector).toBe("#a\\5d b > p");
  expect(document.querySelectorAll(selector)).toHaveLength(1);
  document.body.innerHTML = "";
});
