import { waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { postNotice } from "@/lib/notify";
import { tellSent } from "./followupBodies";

vi.mock("@/lib/notify", () => ({ postNotice: vi.fn() }));

const original = Object.getOwnPropertyDescriptor(navigator, "clipboard");

afterEach(() => {
  if (original === undefined) {
    Reflect.deleteProperty(navigator, "clipboard");
  } else {
    Object.defineProperty(navigator, "clipboard", original);
  }
});

it("warns that the answer could not be copied, rather than throwing, on a page with no clipboard", async () => {
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
  tellSent({ copy: { done: "Copied", failed: "Couldn't copy the answer", text: "hi" } });
  await waitFor(() =>
    expect(postNotice).toHaveBeenCalledWith({
      area: "Follow-ups",
      kind: "warning",
      title: "Couldn't copy the answer",
    }),
  );
});
