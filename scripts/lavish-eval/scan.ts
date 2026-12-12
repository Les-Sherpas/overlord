/** What an artifact's HTML holds that the lint rules read, collected with Bun's HTMLRewriter (no dependency). */

export type Attribute = { readonly tag: string; readonly name: string; readonly value: string };

export type Scan = {
  readonly attributes: Attribute[];
  /** One entry per `<form>`: whether it carries `data-lavish-question`. */
  readonly forms: boolean[];
  readonly scripts: string[];
  readonly sheets: string[];
};

const COMMENT = /\/\*[\s\S]*?\*\//gu;
const DECLARATION = /(?:^|[{;])\s*(?<property>[a-z-]+)\s*:\s*(?<value>[^;{}]*)/giu;
const WHITESPACE = /\s+/u;

export async function scan(html: string): Promise<Scan> {
  const found: Scan = { attributes: [], forms: [], scripts: [], sheets: [] };
  await new HTMLRewriter()
    .on("*", {
      element(el) {
        for (const [name, value] of el.attributes) {
          found.attributes.push({ name, tag: el.tagName.toLowerCase(), value });
        }
      },
    })
    .on("form", {
      element(el) {
        found.forms.push(el.hasAttribute("data-lavish-question"));
      },
    })
    .on("style", {
      element() {
        found.sheets.push("");
      },
      text(chunk) {
        found.sheets[found.sheets.length - 1] += chunk.text;
      },
    })
    .on("script", {
      element() {
        found.scripts.push("");
      },
      text(chunk) {
        found.scripts[found.scripts.length - 1] += chunk.text;
      },
    })
    .transform(new Response(html))
    .text();
  return found;
}

/** The `property: value` pairs of a stylesheet or of a `style` attribute. */
export function declarations(css: string): { readonly property: string; readonly value: string }[] {
  return [...css.replace(COMMENT, "").matchAll(DECLARATION)].map((m) => ({
    property: (m.groups?.["property"] ?? "").toLowerCase(),
    value: m.groups?.["value"] ?? "",
  }));
}

/** Every stylesheet text of the page: `<style>` elements and `style` attributes. */
export function cssTexts(page: Scan): string[] {
  return [...page.sheets, ...page.attributes.filter((a) => a.name === "style").map((a) => a.value)];
}

export function classTokens(page: Scan): string[] {
  return page.attributes
    .filter((a) => a.name === "class")
    .flatMap((a) => a.value.split(WHITESPACE))
    .filter((token) => token !== "");
}
