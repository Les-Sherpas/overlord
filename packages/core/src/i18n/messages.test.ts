import { createElement, isValidElement, type ReactNode } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "./language";
import { format, messages, placeholders } from "./messages";
import { serverText } from "./serverText";

afterEach(() => setLanguage("en"));

/** A node as markup: an element's tag around its children, a fragment its children alone. */
function markup(node: ReactNode): string {
  if (Array.isArray(node)) {
    return node.map(markup).join("");
  }
  if (isValidElement<{ children?: ReactNode }>(node)) {
    const inner = markup(node.props.children);
    return typeof node.type === "string" ? `<${node.type}>${inner}</${node.type}>` : inner;
  }
  return typeof node === "string" || typeof node === "number" ? String(node) : "";
}

const say = messages({
  en: {
    count: "{n:# session|# sessions} left",
    link: "Read <docs>the docs</docs> of {name}",
    plain: "Save {{ USER }}",
  },
  fr: {
    count: "{n:# session restante|# sessions restantes}",
    link: "Lisez <docs>la doc</docs> de {name}",
    plain: "Enregistrer {{ USER }}",
  },
});

describe("messages", () => {
  it("reads the current language", () => {
    expect(say("plain")).toBe("Save {{ USER }}");
    setLanguage("fr");
    expect(say("plain")).toBe("Enregistrer {{ USER }}");
  });

  it("picks the plural form by the language's rules: French says one for 0 and 1", () => {
    expect([0, 1, 2].map((n) => say("count", { n }))).toEqual([
      "0 sessions left",
      "1 session left",
      "2 sessions left",
    ]);
    setLanguage("fr");
    expect([0, 1, 2].map((n) => say("count", { n }))).toEqual([
      "0 session restante",
      "1 session restante",
      "2 sessions restantes",
    ]);
  });

  it("draws a tag with its function and leaves a missing parameter as written", () => {
    const node = say.rich("link", {
      docs: (inner) => createElement("a", { href: "/d" }, inner),
      name: "Ann",
    });
    expect(markup(node)).toBe("Read <a>the docs</a> of Ann");
    expect(format("Hi {who}")).toBe("Hi {who}");
  });

  it("lists a text's placeholders, tags included", () => {
    expect(placeholders("{a} <b>x {n:one|many}</b> <c/>")).toEqual(["<b>", "<c/>", "{a}", "{n:}"]);
  });
});

describe("serverText", () => {
  it("reads as overlordd wrote it in English and when it has no French", () => {
    setLanguage("fr");
    expect(serverText("No such text anywhere", {})).toBe("No such text anywhere");
    setLanguage("en");
    expect(serverText("Panel language", {})).toBe("Panel language");
  });
});
