import { expect, test as it } from "bun:test";
import { fakeHost } from "@overlord/plugin-sdk/testing";
import { start } from "./web/main.js";

function page() {
  const elements = { "#workspace": { textContent: "" } };
  return {
    elements,
    querySelector: (/** @type {string} */ selector) =>
      selector === "#workspace" ? elements["#workspace"] : null,
  };
}

it("the screen names the workspace and sets its badge and subtitle", async () => {
  const host = fakeHost({ workspace: "Lab" });
  const view = page();
  await start(host, view);
  expect(view.elements["#workspace"].textContent).toBe("Lab");
  expect(host.badge).toEqual({ count: 1, label: "greeting" });
  expect(host.subtitle).toBe("Lab");
});

it("a refused badge fails the start", async () => {
  const host = fakeHost();
  host.refuseNext("unavailable", "no tab");
  await expect(start(host, page())).rejects.toThrow("no tab");
});
