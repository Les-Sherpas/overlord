/** Asks and approvals waiting on the owner, for the Questions stories. */
import type { AskJson, NodeApproval, UserApproval } from "@overlord/api/client/types.gen";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";

const PROJECT = "/test/workspace";
const MINUTE = 60_000;
const ago = (minutes: number) => new Date(Date.now() - minutes * MINUTE).toISOString();

export const DEPLOY =
  '<form><p>Billing v2 is merged. Deploy it to production now?</p><fieldset><legend>Deploy</legend><label><input type="radio" name="go" value="now" checked> Now</label><label><input type="radio" name="go" value="tonight"> Tonight, after 22:00</label></fieldset></form>';
export const KEY =
  '<form><p>Stripe\'s test key expired. Paste the new one?</p><label>Key <input name="key"></label></form>';

export const ASKS: readonly AskJson[] = [
  { call: null, created: ago(120), html: DEPLOY, id: 2, session: "Lead", slug: null, urgent: null },
  {
    call: null,
    created: ago(60 * 30),
    html: KEY,
    id: 3,
    session: "Lead",
    slug: null,
    urgent: null,
  },
  {
    ...(fixture.asks[0] as AskJson),
    call: null,
    created: ago(15),
    slug: "billing-v2",
    urgent: "The release window closes at 18:00.",
  },
];

export const MERGE: UserApproval = {
  argv: ["merge", "admin", "ask", "--repo", "Les-Sherpas/overlord", "--pr", "142"],
  decided: null,
  id: 4,
  requested: ago(8),
  requester: "Lead",
  requester_kind: "session",
  state: "pending",
  verb: "merge admin ask",
  why: "an admin merge past the base branch policy is the user's yes",
  workspace: PROJECT,
};

export const BREW: NodeApproval = {
  command: '/bin/bash -c "$(curl -fsSL https://brew.example/install.sh)"',
  command_sha256: "3f2a9c41d7e05b6a8c1f4e2d9b7a6c5e4d3c2b1a0f9e8d7c6b5a4f3e2d1c0b9a",
  decided: null,
  node: "nd_7f3a0c1e9b2d4a6f8e0c2b4d6f8a0c1e",
  node_name: "laptop-demo",
  request: "ap_01JF7Q8M2X3Y4Z5A6B7C8D9E0F",
  requested: ago(5),
  run_sent: false,
  script_sha256: null,
  session: "Ann",
  state: "pending",
  why: "Homebrew is not installed on this laptop.",
};

export const CARD_ASK: AskJson = {
  call: "toolu_panel",
  card: {
    actions: [
      { danger: false, default: true, id: "install", label: "Install" },
      { danger: false, default: false, id: "revise", label: "Revise" },
      { danger: true, default: false, id: "drop", label: "Drop it" },
    ],
    body: "<h3>Tasks panel v2</h3><p>One row per open task: its title, its slot and what it waits on, the oldest first.</p><table><tr><th>Task</th><th>Waits on</th></tr><tr><td>apt-timeout</td><td>review</td></tr><tr><td>card-body-theme</td><td>CI</td></tr></table>",
    id: "tasks-panel",
    title: "Install the Tasks panel v2?",
  },
  created: ago(12),
  html: "<form></form>",
  id: 5,
  session: "Lead",
  slug: null,
  urgent: null,
};
