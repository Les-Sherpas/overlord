/**
 * The ready-made Cite button a plugin puts on one of its rows (contract 1.6): a `<button class="overlord-cite">` with
 * the quote icon and "Cite", drawn like the host's own Cite by the kit's `plugin.css`. A click calls the kit's `cite`;
 * once the host took it the button reads "Cited" for `CITED_MS`, and a refusal leaves "Cite" with the host's message
 * as its title. The kit builds it with the page's `document`; the SDK has no DOM of its own, so it names only what it
 * uses of one.
 */
import type { CiteRow } from "./kit.ts";

/** What the button uses of an element. */
export type CiteElement = {
  setAttribute(name: string, value: string): void;
  removeAttribute(name: string): void;
  append(...nodes: CiteElement[]): void;
  replaceChildren(...nodes: CiteElement[]): void;
  textContent: string | null;
};

/** What the button is: an element that hears clicks. */
export type CiteButtonElement = CiteElement & {
  type: string;
  addEventListener(type: "click", listener: () => void): void;
};

/** What the button uses of the page's document. */
export type CiteDocument = {
  createElement(tag: "button"): CiteButtonElement;
  createElement(tag: "span"): CiteElement;
  createElementNS(namespace: "http://www.w3.org/2000/svg", tag: string): CiteElement;
};

/** How long the button reads "Cited" once the host took the citation. */
export const CITED_MS = 2000;

const SVG = "http://www.w3.org/2000/svg";
const QUOTE = [
  "M16 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z",
  "M5 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z",
];
const CHECK = ["M20 6 9 17l-5-5"];

function icon(doc: CiteDocument, paths: readonly string[]): CiteElement {
  const svg = doc.createElementNS(SVG, "svg");
  for (const [name, value] of [
    ["aria-hidden", "true"],
    ["viewBox", "0 0 24 24"],
    ["fill", "none"],
    ["stroke", "currentColor"],
    ["stroke-width", "2"],
    ["stroke-linecap", "round"],
    ["stroke-linejoin", "round"],
  ] as const) {
    svg.setAttribute(name, value);
  }
  for (const d of paths) {
    const path = doc.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

/** A Cite button for `row` whose click runs `cite`; see the module's comment. */
export function buildCiteButton(
  doc: CiteDocument,
  cite: (row: CiteRow) => Promise<void>,
  row: CiteRow,
): CiteButtonElement {
  const button = doc.createElement("button");
  button.type = "button";
  button.setAttribute("class", "overlord-cite");
  const show = (cited: boolean): void => {
    const label = doc.createElement("span");
    label.textContent = cited ? "Cited" : "Cite";
    button.replaceChildren(icon(doc, cited ? CHECK : QUOTE), label);
    button.setAttribute("aria-label", `${cited ? "Cited" : "Cite"}: ${row.title}`);
    button.setAttribute("aria-pressed", cited ? "true" : "false");
  };
  show(false);
  button.setAttribute("title", "Cite in the main session's chat");
  button.addEventListener("click", () => {
    button.setAttribute("aria-busy", "true");
    cite(row).then(
      () => {
        button.removeAttribute("aria-busy");
        button.removeAttribute("data-refused");
        button.setAttribute("title", "Cited in the main session's next message");
        show(true);
        setTimeout(() => {
          show(false);
          button.setAttribute("title", "Cite in the main session's chat");
        }, CITED_MS);
      },
      (error: unknown) => {
        button.removeAttribute("aria-busy");
        button.setAttribute("data-refused", "true");
        button.setAttribute(
          "title",
          error instanceof Error ? error.message : "The host refused the citation.",
        );
        show(false);
      },
    );
  });
  return button;
}
