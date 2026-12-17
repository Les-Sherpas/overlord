/**
 * A node session's machine as every surface draws it (decision D15: a badge on the existing row, no node page): the
 * node's name as the badge, whether it answers, and when it last sent its `load`. overlordd reports it on each session
 * of the snapshot's status (`HomeView.node`); a session this machine runs has none.
 */
import type { SessionNode, Snapshot } from "@overlord/api/client/types.gen";
import { locale } from "../i18n/language";
import { agoPast } from "../time";
import { sessionNodeText } from "./sessionNode.i18n";

/** What the node of a session is now: answering; asleep (silent past 45 s, its sessions parked until it is back); or
 * revoked (its sessions parked for good). */
export type NodeState = "online" | "asleep" | "revoked";

/** A session's node as a row, a chat head and a panel draw it. */
export type NodeView = {
  /** The node's name: the session's badge. */
  readonly badge: string;
  readonly state: NodeState;
  /** The state in words beside the badge: null while the node answers, `node asleep` or `node revoked` otherwise. */
  readonly stateWord: string | null;
  /** When its last `load` came and the load average it reported (`last load 12s ago, load 0.42`); null before the
   * first since overlordd started. */
  readonly lastLoad: string | null;
  /** The panel's status line, every fact on one line: `Runs on node laptop · online · last load 12s ago, load 0.42`. */
  readonly line: string;
};

/** The state of `node`: revoked wins, then asleep while its session is parked or its node does not answer. */
export function nodeState(node: SessionNode): NodeState {
  if (node.parked === "revoked") {
    return "revoked";
  }
  return node.parked === "silent" || !node.online ? "asleep" : "online";
}

/** The words of a state that needs them; an answering node needs none. */
const STATE_WORD: Record<NodeState, "asleep" | "revoked" | null> = {
  asleep: "asleep",
  online: null,
  revoked: "revoked",
};

/** The view of `node` at `now` (epoch ms). Every age reads as the page's others do (`agoPast`). */
export function nodeView(node: SessionNode, now: number): NodeView {
  const state = nodeState(node);
  const stateKey = STATE_WORD[state];
  const stateWord = stateKey === null ? null : sessionNodeText(stateKey);
  const loadAt =
    node.load_at === null ? null : sessionNodeText("lastLoad", { ago: agoPast(node.load_at, now) });
  const lastLoad =
    loadAt === null || node.load_average === null
      ? loadAt
      : sessionNodeText("load", {
          average: node.load_average.toLocaleString(locale(), {
            maximumFractionDigits: 2,
            minimumFractionDigits: 2,
          }),
          lastLoad: loadAt,
        });
  const status =
    stateWord === null
      ? sessionNodeText("online")
      : node.parked_since === null
        ? stateWord
        : sessionNodeText("parked", { ago: agoPast(node.parked_since, now), state: stateWord });
  return {
    badge: node.name,
    lastLoad,
    line: sessionNodeText("runsOn", {
      load: lastLoad ?? sessionNodeText("noLoad"),
      node: node.name,
      status,
    }),
    state,
    stateWord,
  };
}

/** Each session of `snapshot` that runs on a node, by name, with that node. */
export function sessionNodes(snapshot: Snapshot): ReadonlyMap<string, SessionNode> {
  const nodes = new Map<string, SessionNode>();
  for (const session of snapshot.status?.sessions ?? []) {
    if (session.node != null) {
      nodes.set(session.name, session.node);
    }
  }
  return nodes;
}
