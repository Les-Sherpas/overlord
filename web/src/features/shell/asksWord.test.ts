import { expect, it } from "vitest";
import { asksWord } from "./asksWord";

it("says the count with the singular for one and the plural otherwise", () => {
  expect([1, 2].map(asksWord)).toEqual(["1 ask", "2 asks"]);
});
