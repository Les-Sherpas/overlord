import type { MessagePin } from "@overlord/api/client/types.gen";
import { USER } from "@overlord/core/chat/cite";

const MINUTE = 60_000;
const ago = (minutes: number) => Date.now() - minutes * MINUTE;

/** Three pins for stories, newest pinned first: the user's message, a session's reply, and a reply that carried a lens. */
export const MESSAGE_PINS: readonly MessagePin[] = [
  {
    author: USER,
    entry_key: "k-user-1",
    id: "mp-3",
    lens_id: null,
    pinned_ts: ago(5) / 1000,
    said_ts: ago(42),
    session: "billing-v2",
    text: "Can we keep the old invoice numbers until the migration is verified on staging?",
  },
  {
    author: "Ann",
    entry_key: "k-reply-2",
    id: "mp-2",
    lens_id: null,
    pinned_ts: ago(30) / 1000,
    said_ts: ago(40),
    session: "billing-v2",
    text: "Yes: the numbering stays as it is. The migration only adds a column and backfills it on the next run.",
  },
  {
    author: "Cy",
    entry_key: "k-reply-9",
    id: "mp-1",
    lens_id: "lens-cost-table",
    pinned_ts: ago(90) / 1000,
    said_ts: ago(120),
    session: "hotfix-login",
    text: "Here is the cost comparison for the two providers.",
  },
];
