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

/** The lens the third pin carried, as `GET /api/lenses/{id}` answers it: a small comparison on the kit's classes. */
export const COST_LENS = {
  actions: [],
  question: null,
  html: '<ul class="ov-list"><li class="ov-row"><span class="ov-row-title">North</span><span class="ov-row-meta">€410 / month</span></li><li class="ov-row"><span class="ov-row-title">Harbor</span><span class="ov-row-meta">€385 / month</span></li></ul>',
  id: "lens-cost-table",
  placement: "chat",
  script: null,
  session: "Cy",
  set_by: "Cy",
  set_ts: 1_800_000_000,
  created_ts: 1_800_000_000,
  template: null,
  title: "Provider costs",
};
