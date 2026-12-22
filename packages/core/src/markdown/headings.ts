/** Where a heading in a Markdown file is marked as what its `#id` links scroll to, never an `id` the page could share. */
export const ANCHOR_ATTR = "data-anchor";

/** The part of a hast node the heading pass reads. */
export type HastNode = {
  type: string;
  tagName?: string;
  value?: string;
  properties?: Record<string, unknown>;
  children?: HastNode[];
};

function textOf(node: HastNode): string {
  return node.type === "text" ? (node.value ?? "") : (node.children ?? []).map(textOf).join("");
}

/** A heading's words as GitHub's fragment for it: lower case, punctuation dropped, each space a `-`. */
export function slugOf(words: string): string {
  return words
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .replace(/\s/gu, "-");
}

/** Marks each heading of a hast tree with a slug unique within that document, in place. */
export function markHeadings(root: HastNode): void {
  const used = new Map<string, number>();
  const visit = (node: HastNode): void => {
    if (node.type === "element" && /^h[1-6]$/u.test(node.tagName ?? "")) {
      const base = slugOf(textOf(node));
      let slug = base;
      let suffix = used.get(base) ?? 0;
      while (used.has(slug)) {
        slug = `${base}-${++suffix}`;
      }
      used.set(base, suffix);
      used.set(slug, 0);
      node.properties = { ...node.properties, dataAnchor: slug };
      return;
    }
    node.children?.forEach(visit);
  };
  visit(root);
}
