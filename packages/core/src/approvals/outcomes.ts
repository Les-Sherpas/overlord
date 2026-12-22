import type { NodeApproval, UserApproval } from "@overlord/api/client/types.gen";
import { cardView } from "../node/approval";
import type { NoticeKind } from "../notify/notify";
import { userApprovalCardView } from "./approvals";

/**
 * What came of an approval once it leaves the Brief: an approval shows there only while it waits, and its
 * outcome ("It ran, once.", "Denied.") goes to the notifications' centre instead, kept there as the record of it.
 */

/** The notice an approval's new state makes. */
export type ApprovalOutcome = {
  /** One notice per approval and state: `user:<id>:<state>` or `node:<node>/<request>:<state>`. */
  readonly key: string;
  readonly kind: NoticeKind;
  readonly title: string;
  readonly body: string;
  readonly session: string | undefined;
};

/** Each approval still moving, by key, with its state: a later state of one of these is an outcome to tell. */
export type LiveApprovals = ReadonlyMap<string, string>;

const TONE_KIND: Readonly<Record<"info" | "neutral" | "ok" | "warn", NoticeKind>> = {
  info: "info",
  neutral: "info",
  ok: "success",
  warn: "warning",
};

/** A user approval moves while it waits, and once approved until its call runs or the approval lapses. */
const USER_LIVE: Readonly<Record<UserApproval["state"], boolean>> = {
  approved: true,
  denied: false,
  expired: false,
  pending: true,
  used: false,
};
/** A node's request moves while it waits and while its approval is being sent. */
const NODE_LIVE: Readonly<Record<NodeApproval["state"], boolean>> = {
  approved: false,
  approving: true,
  cancelled: false,
  denied: false,
  pending: true,
  refused: false,
};

type Seen = {
  readonly key: string;
  readonly state: string;
  readonly live: boolean;
  readonly watchAfterReceipt?: boolean;
  readonly outcome: () => Omit<ApprovalOutcome, "key">;
};

function seenOf(users: readonly UserApproval[], nodes: readonly NodeApproval[]): Seen[] {
  return [
    ...users.map((a) => ({
      key: `user:${a.id}`,
      live: USER_LIVE[a.state],
      outcome: () => {
        const card = userApprovalCardView(a);
        return {
          body: card.outcome ?? "",
          kind: TONE_KIND[card.status.tone],
          session: a.requester_kind === "session" ? a.requester : undefined,
          title: `${a.verb} #${a.id}: ${card.status.word.toLowerCase()}`,
        };
      },
      state: a.state,
    })),
    ...nodes.map((a) => ({
      key: `node:${a.node}/${a.request}`,
      live: NODE_LIVE[a.state],
      // A receipt can be followed by a refusal once the node tries to obtain local confirmation.
      watchAfterReceipt: a.state === "approved",
      outcome: () => {
        const card = cardView(a);
        return {
          body: card.outcome ?? "",
          kind: TONE_KIND[card.status.tone],
          session: a.session,
          title: `${card.title}: ${card.status.word.toLowerCase()}`,
        };
      },
      state: a.state,
    })),
  ];
}

/**
 * The outcomes since `was`: every approval `was` held moving whose state changed to a decided one. `was` null (the
 * first read) tells nothing, so a page load never repeats what came before it. `live` is what to pass next time.
 */
export function approvalOutcomes(
  was: LiveApprovals | null,
  users: readonly UserApproval[],
  nodes: readonly NodeApproval[],
): { readonly outcomes: readonly ApprovalOutcome[]; readonly live: LiveApprovals } {
  const seen = seenOf(users, nodes);
  const outcomes: ApprovalOutcome[] = [];
  if (was !== null) {
    for (const one of seen) {
      const before = was.get(one.key);
      // A state still moving (waiting, being sent, approved and not yet used) is no outcome.
      if (before !== undefined && before !== one.state && !one.live) {
        outcomes.push({ ...one.outcome(), key: `${one.key}:${one.state}` });
      }
    }
  }
  return {
    live: new Map(
      seen.filter((one) => one.live || one.watchAfterReceipt).map((one) => [one.key, one.state]),
    ),
    outcomes,
  };
}
