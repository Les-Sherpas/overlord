import type { TodoListed } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import type { MessageRow } from "@overlord/core/messages/rows";
import { messageRows } from "@overlord/core/messages/rows";
import type { PanelLink } from "@overlord/core/panel/context";
import type { View } from "@overlord/core/table/view";
import { MailCheckIcon } from "lucide-react";
import { PageHeader } from "@/components/page/PageHeader";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDataTable } from "@/features/table/useDataTable";
import { messageColumns } from "./columns";

/** The Messages page's view with nothing in its URL: grouped by state, the oldest message first. */
export const MESSAGES_VIEW: View = {
  filters: {},
  group: "state",
  q: "",
  // The state first (its words sort to-answer, answered, ignored), so a group never rises above one that waits on a reply.
  sort: [
    { desc: false, id: "state" },
    { desc: true, id: "age" },
  ],
};

/**
 * The Messages page: the inbound messages the scouts found (Slack, Gmail, WhatsApp, iMessage) grouped by state, those still
 * waiting on a reply first and the oldest on top. A message counts as answered once its todo is done or its reply
 * went out, ignored once set aside as noise, cancelled or stale; those two groups start folded. Read-only: a row's link
 * opens the message on its own service.
 */
export function MessagesPage({
  waiting,
  waitingTotal,
  handled,
  error,
  project,
  now,
  view,
  onView,
  open,
  hrefOf,
}: {
  readonly waiting: readonly TodoListed[];
  /** How many messages wait in all; above `waiting.length` the newest ones were not read. */
  readonly waitingTotal: number;
  readonly handled: readonly TodoListed[];
  readonly open: (link: PanelLink) => void;
  readonly error: string | null;
  readonly project: string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly hrefOf: (link: PanelLink) => string;
}) {
  const rows: MessageRow[] = messageRows([...waiting, ...handled]);
  const list = useDataTable<MessageRow>({
    columns: messageColumns({ now }),
    defaults: { folded: ["state:answered", "state:ignored"], sort: MESSAGES_VIEW.sort },
    empty: {
      description:
        "Messages found in Slack, Gmail, WhatsApp and iMessage that wait on your reply show here.",
      icon: <MailCheckIcon />,
      title: "No message to answer",
    },
    groups: [{ id: "state", label: "State" }],
    label: "Messages",
    name: "messages",
    noun: (n) => (n === 1 ? "message" : "messages"),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      attention: (r) => (r.state === "answer" && r.unseen ? "warn" : undefined),
      name: (r) => r.title,
    },
    rows,
    toolbarOptions: { searchLabel: "/ search messages" },
    view,
  });
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={NO_VOCAB}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <PageHeader title="Messages" toolbar={rows.length === 0 ? undefined : list.toolbar} />
        {error === null ? null : (
          <p className="text-sm text-destructive" role="alert">
            Couldn't read the messages: {error}
          </p>
        )}
        {waitingTotal > waiting.length ? (
          <p className="text-xs text-muted-foreground">
            Showing the {waiting.length} oldest of {waitingTotal} open messages: answer or set some
            aside to see the newer ones.
          </p>
        ) : null}
        {/* A failed read with nothing to show says so alone, not also "No message to answer". */}
        {error !== null && rows.length === 0 ? null : list.body}
      </div>
    </WorkspacePage>
  );
}
