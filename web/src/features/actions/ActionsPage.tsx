import type { ActionsDueView, AskJson, PinView } from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type ActionRow, actionRows, SNOOZE_S, unsnoozed } from "@overlord/core/actions/rows";
import { markPinDone } from "@overlord/core/notes/markDone";
import { type PanelLink, sessionLink, usePanel } from "@overlord/core/panel/context";
import type { View } from "@overlord/core/table/view";
import { ago, msOf } from "@overlord/core/time";
import { ListChecksIcon } from "lucide-react";
import { PageHeader } from "@/components/page/PageHeader";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useDataTable } from "@/features/table/useDataTable";
import { plural } from "@/lib/plural";
import { useStoredSizes } from "@/lib/storage";
import { actionColumns } from "./columns";

/** The Actions page's view with nothing in its URL: grouped by criticality, in the page's order. */
export const ACTIONS_VIEW: View = {
  filters: {},
  group: "rank",
  q: "",
  sort: [],
};

/** Where a snooze is remembered: per browser, a row's id to the epoch second its snooze ends. */
const SNOOZE_KEY = "workspace.actions.snoozed";

/** The line under the header: when GitHub and the legacy list were read, and why the last read failed. */
function ReadLine({
  due,
  now,
}: {
  readonly due: ActionsDueView | undefined;
  readonly now: number;
}) {
  if (due === undefined) {
    return null;
  }
  const read =
    due.read_ts === null ? "GitHub not read yet" : `GitHub read ${ago(msOf(due.read_ts), now)}`;
  const legacy =
    due.legacy_file === null
      ? "no a-toi.md"
      : `${due.legacy.length} lines from a-toi.md (read-only)`;
  return (
    <p className="text-xs text-muted-foreground">
      {read}
      {due.reading ? " · reading…" : ""} · {legacy}
      {due.error === null ? null : (
        <span className="block text-foreground">Last read failed: {due.error}</span>
      )}
    </p>
  );
}

function ActionsList({
  rows,
  now,
  view,
  onView,
  snooze,
}: {
  readonly rows: readonly ActionRow[];
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly snooze: (row: ActionRow) => void;
}) {
  const { act, open, project } = usePanel();
  const dock = useDockOrNull();
  const list = useDataTable<ActionRow>({
    columns: actionColumns({
      hooks: {
        done: (r) => {
          if (r.pin !== null) {
            act(markPinDone(r.pin, project, null));
          }
        },
        openRow: (r) => {
          if (r.artifact !== null) {
            dock?.openArtifact(r.artifact);
          } else if (r.session !== null) {
            open(sessionLink(r.session, project));
          }
        },
        snooze,
      },
      now,
    }),
    defaults: { folded: ["rank:4"] },
    empty: {
      description:
        "Nothing waits on you: no pin, Lavish decision, session question, pull request or a-toi.md line.",
      icon: <ListChecksIcon />,
      title: "Nothing to do",
    },
    groups: [
      { id: "rank", label: "Criticality" },
      { id: "source", label: "Source" },
    ],
    label: "Actions",
    name: "actions",
    noun: (n) => plural(n, "action", "actions"),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      // Loud only when the row is pressing: a legacy line that merely mentions money or production, with no deadline, is not.
      attention: (r) =>
        r.rank === 0 && (r.source !== "legacy" || r.dueTs !== null)
          ? "destructive"
          : r.rank === 1
            ? "warn"
            : undefined,
      name: (r) => r.what,
    },
    rows,
    toolbarOptions: { searchLabel: "/ search actions" },
    view,
  });
  return (
    <>
      <PageHeader title="Actions" toolbar={rows.length === 0 ? undefined : list.toolbar} />
      {list.body}
    </>
  );
}

/**
 * The Actions page: everything that waits on the user in one list, most critical first (money, production or minors;
 * then a deadline within three days; then a session blocked on their answer; then the rest; a legacy line whose pull
 * request or issue is merged or closed last, folded, as probably done). Sources: the open pins (a published artifact's
 * is a Lavish decision), every session's open questions, the pull requests waiting on their review or assigned to them,
 * and the legacy list a-toi.md, read-only. A pin's row ends it (Done) or hides it for a day in this browser (Snooze).
 */
export function ActionsPage({
  pins,
  asks,
  due,
  project,
  now,
  view,
  onView,
  open,
  hrefOf,
}: {
  readonly pins: readonly PinView[];
  readonly asks: readonly AskJson[];
  readonly due: ActionsDueView | undefined;
  readonly project: string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
}) {
  const [snoozed, setSnoozed] = useStoredSizes(SNOOZE_KEY);
  const nowS = now / 1000;
  const rows = unsnoozed(actionRows(pins, asks, due, nowS), snoozed, nowS);
  const snooze = (row: ActionRow) => {
    const live = Object.fromEntries(Object.entries(snoozed).filter(([, until]) => until > nowS));
    setSnoozed({ ...live, [row.id]: nowS + SNOOZE_S });
  };
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={NO_VOCAB}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <ActionsList now={now} onView={onView} rows={rows} snooze={snooze} view={view} />
        <ReadLine due={due} now={now} />
      </div>
    </WorkspacePage>
  );
}
