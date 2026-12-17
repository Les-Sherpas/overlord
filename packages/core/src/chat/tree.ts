import { zMessage } from "@overlord/api/events";
import { z } from "zod";
import { wordsOf } from "./cite";
import { messageEntries } from "./fold";
import { parseEach } from "./parseEach";
import { plainTaskRefs } from "./tasks";

const TEXT_CUT = 120;

/**
 * One node of the session tree (`GET /tree`, `crates/overlord/src/api/session_tree.rs`): a message, under its nearest drawn ancestor.
 * The list is flat and depth first, so a long session's deep chain is never walked on the stack.
 */
const zNode = z.looseObject({
  id: z.string(),
  parentId: z.string().nullable(),
  message: z.unknown(),
  label: z.string().optional(),
});
type Node = z.infer<typeof zNode>;

/** When a node was written: its message's timestamp, then its place in the list for nodes without one. */
type Stamp = readonly [at: number, index: number];

function later(a: Stamp, b: Stamp): boolean {
  return a[0] === b[0] ? a[1] > b[1] : a[0] > b[0];
}

/** One line of the dialog: a user or assistant message, indented once per fork above it. */
export type TreeRow = {
  readonly id: string;
  readonly role: "user" | "assistant";
  readonly text: string;
  readonly depth: number;
  /** On the branch the session is on, its leaf included. */
  readonly active: boolean;
  readonly leaf: boolean;
  readonly label?: string;
};

/** The line a node draws as: a user's words, or an assistant's words or tool lines; null for any other entry. */
function lineOf(node: Node): { role: "user" | "assistant"; text: string } | null {
  const message = zMessage.safeParse(node.message).data;
  if (message === undefined) {
    return null;
  }
  const { role } = message;
  if (role !== "user" && role !== "assistant") {
    return null;
  }
  const drawn = messageEntries(message);
  const said = drawn.find((e) => e.role === role)?.text;
  // A cited message reads as its own words (its comments when it has no body), never its citations' markers.
  const words = role === "user" && said !== undefined ? wordsOf(said) : said;
  const text =
    words ??
    drawn
      .filter((e) => e.role === "tool")
      .map((e) => e.text)
      .join(", ");
  const first = plainTaskRefs(text).trim().split("\n")[0]?.trim() ?? "";
  if (first === "") {
    return null;
  }
  return { role, text: first.length <= TEXT_CUT ? first : `${first.slice(0, TEXT_CUT - 1)}…` };
}

/** The newest stamp under each node, itself included. The list is depth first: a node's children come after it. */
function newestUnder(
  parsed: readonly Node[],
  parents: ReadonlyMap<string, string | null>,
): Map<string, Stamp> {
  const newest = new Map<string, Stamp>();
  for (let index = parsed.length - 1; index >= 0; index -= 1) {
    const node = parsed[index];
    if (node === undefined) {
      continue;
    }
    const own: Stamp = [zMessage.safeParse(node.message).data?.timestamp ?? -Infinity, index];
    const below = newest.get(node.id);
    const stamp = below !== undefined && later(below, own) ? below : own;
    newest.set(node.id, stamp);
    const parent = node.parentId;
    const above = parent === null ? undefined : newest.get(parent);
    if (parent !== null && parents.has(parent) && (above === undefined || later(stamp, above))) {
      newest.set(parent, stamp);
    }
  }
  return newest;
}

/**
 * The session tree as indented lines, newest first: a chain stays at one depth, each branch of a fork goes one deeper,
 * and the branch holding the newest message comes first, so the newest message of all is the top line. A node that
 * draws no line is skipped, its children taking its place; one whose parent is not in the list is a root.
 */
export function treeRows(nodes: readonly unknown[], leafId: string | null): TreeRow[] {
  // i18n-ignore: log label
  const parsed = parseEach(nodes, zNode, "session tree nodes");
  const parents = new Map(parsed.map((n) => [n.id, n.parentId]));
  const children = new Map<string | null, Node[]>();
  for (const node of parsed) {
    const parent = node.parentId !== null && parents.has(node.parentId) ? node.parentId : null;
    const siblings = children.get(parent);
    if (siblings === undefined) {
      children.set(parent, [node]);
    } else {
      siblings.push(node);
    }
  }
  const newest = newestUnder(parsed, parents);
  const oldestFirst = (a: Node, b: Node): number => {
    const [x, y] = [newest.get(a.id), newest.get(b.id)];
    if (x === undefined || y === undefined) {
      return 0;
    }
    if (later(x, y)) {
      return 1;
    }
    return later(y, x) ? -1 : 0;
  };
  const lines = new Map<string, { role: "user" | "assistant"; text: string }>();
  /** The nodes under `parent` that draw a line, each skipped node replaced by its own. */
  const shown = (parent: string | null): Node[] => {
    const out: Node[] = [];
    const pending = [...(children.get(parent) ?? [])].reverse();
    for (let node = pending.pop(); node !== undefined; node = pending.pop()) {
      const line = lineOf(node);
      if (line === null) {
        pending.push(...[...(children.get(node.id) ?? [])].reverse());
      } else {
        lines.set(node.id, line);
        out.push(node);
      }
    }
    return out.sort(oldestFirst);
  };
  const order: { node: Node; depth: number }[] = [];
  const roots = shown(null);
  const stack = roots.map((node) => ({ depth: roots.length > 1 ? 1 : 0, node })).reverse();
  for (let at = stack.pop(); at !== undefined; at = stack.pop()) {
    order.push(at);
    const below = shown(at.node.id);
    const depth = below.length > 1 ? at.depth + 1 : at.depth;
    stack.push(...below.map((node) => ({ depth, node })).reverse());
  }
  const active = new Set<string>();
  for (let id = leafId; id !== null && !active.has(id); id = parents.get(id) ?? null) {
    active.add(id);
  }
  // Built oldest first, each branch after the ones holding older messages; read backwards, the newest leads.
  return order.reverse().flatMap(({ node, depth }) => {
    const line = lines.get(node.id);
    return line === undefined
      ? []
      : [
          {
            ...line,
            active: active.has(node.id),
            depth,
            id: node.id,
            leaf: node.id === leafId,
            ...(node.label === undefined ? {} : { label: node.label }),
          },
        ];
  });
}
