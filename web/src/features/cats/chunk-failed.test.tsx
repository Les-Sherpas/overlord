import { act, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CatStripGate } from "./CatStripGate";
import { setCats } from "./store";

// The strip's chunk fails to load, as a stale or offline bundle would.
vi.mock("@spare-cycles/cats/react", () => {
  throw new Error("chunk unavailable");
});

afterEach(() => {
  window.localStorage.clear();
});

it("draws nothing and reports it when the strip's chunk fails to load", async () => {
  const error = vi.spyOn(console, "error").mockImplementation(() => undefined);
  render(<CatStripGate />);
  act(() => setCats(true));
  await waitFor(() => expect(error).toHaveBeenCalledWith("cats: unavailable", expect.anything()));
  expect(document.querySelector("[data-cats-floor]")?.childElementCount).toBe(0);
});
