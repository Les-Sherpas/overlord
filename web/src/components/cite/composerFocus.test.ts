import { afterEach, describe, expect, it, vi } from "vitest";
import { focusComposer, focusingCite, focusSend } from "./composerFocus";

afterEach(() => {
  document.body.innerHTML = "";
});

describe("focusSend", () => {
  it("focuses Send when it can send", () => {
    document.body.innerHTML =
      '<textarea role="combobox" aria-label="Message"></textarea><button data-composer-send="" type="button">Send</button>';
    focusSend();
    expect(document.activeElement?.textContent).toBe("Send");
  });

  it("focuses the box while Send is disabled, so what is typed next is what is sent", () => {
    document.body.innerHTML =
      '<textarea role="combobox" aria-label="Message"></textarea><button data-composer-send="" disabled type="button">Send</button>';
    focusSend();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Message");
  });

  it("does nothing without a composer", () => {
    expect(() => focusSend()).not.toThrow();
  });
});

describe("focusComposer", () => {
  it("focuses the box, never Send", () => {
    document.body.innerHTML =
      '<textarea role="combobox" aria-label="Message"></textarea><button data-composer-send="" type="button">Send</button>';
    focusComposer();
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Message");
  });
});

describe("focusingCite", () => {
  it("cites with its queue key, then focuses the box", async () => {
    document.body.innerHTML =
      '<textarea role="combobox" aria-label="Message"></textarea><button data-composer-send="" type="button">Send</button>';
    const cite = vi.fn();
    const citation = { excerpt: "this", source: { at: null, author: "Lead", key: null } };
    focusingCite(cite)(citation, "key");
    expect(cite).toHaveBeenCalledExactlyOnceWith(citation, "key");
    await vi.waitFor(() =>
      expect(document.activeElement?.getAttribute("aria-label")).toBe("Message"),
    );
  });
});
