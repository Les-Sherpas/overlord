type MdNode = {
  type: string;
  value?: string;
  children?: MdNode[];
};

/** `value` cut at each newline: its text pieces with a `break` node between two. */
function split(value: string): MdNode[] {
  const out: MdNode[] = [];
  value.split("\n").forEach((piece, i) => {
    if (i > 0) {
      out.push({ type: "break" });
    }
    if (piece !== "") {
      out.push({ type: "text", value: piece });
    }
  });
  return out;
}

function walk(node: MdNode): void {
  if (node.children === undefined) {
    return;
  }
  node.children = node.children.flatMap((child) => {
    if (child.type === "text" && child.value?.includes("\n") === true) {
      return split(child.value);
    }
    walk(child);
    return [child];
  });
}

/**
 * The remark plugin: a single newline inside a paragraph is a line break, as a note's writer means it, not the space
 * CommonMark folds it into. Code (`inlineCode`, `code`) holds its text in `value`, never in a `text` child: untouched.
 */
export function remarkLineBreaks() {
  return (tree: MdNode): void => walk(tree);
}
