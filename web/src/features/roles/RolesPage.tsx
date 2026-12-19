import type { Snapshot } from "@overlord/api/client/types.gen";
import { shown } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { type PanelLink, sessionLink, ticketLink } from "@overlord/core/panel/context";
import { boardSlots, type RoleRow, roleRows } from "@overlord/core/roles/rows";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { BriefcaseBusinessIcon } from "lucide-react";
import { PageHeader } from "@/components/organisms/PageHeader";
import type { AttentionTone } from "@/features/table/BodyRow";
import { useDataTable } from "@/features/table/useDataTable";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { roleColumns } from "./columns";
import { SlotBoard } from "./SlotBoard";

/** The Roles & jobs page's view with nothing in its URL: by kind (scouts, jobs), by name. */
export const ROLES_VIEW: View = {
  filters: {},
  group: "kind",
  q: "",
  sort: [{ desc: false, id: "name" }],
};

/**
 * A session that stopped, a scout or job whose last run failed, or a failing watcher is down; a stalled session or a
 * stale watcher is stuck.
 */
function roleAttention(r: RoleRow): AttentionTone | undefined {
  const watcher = r.watcher?.line.state ?? null;
  if (r.session?.status === "stopped" || r.run?.phase === "error" || watcher === "failing") {
    return "destructive";
  }
  return r.session?.status === "stalled" || watcher === "stale" ? "warn" : undefined;
}

/** What a row opens: a standing session its chat, a watcher its ticket's panel; the others nothing. */
function roleLink(r: RoleRow, project: string): PanelLink | null {
  if (r.watcher !== null) {
    return ticketLink(r.watcher.line.slug, project);
  }
  return r.session === null ? null : sessionLink(r.name, project);
}

/** What a row's link opens, said to a keyboard and a screen reader; a watcher's last error rides on it. */
function roleHint(r: RoleRow, vocab: Vocab): string | null {
  if (r.watcher !== null) {
    const open = `Open its ${word(vocab, "ticket")}`;
    const { error } = r.watcher.line;
    return error === null ? open : `${open}. Last error: ${error}`;
  }
  return r.session === null ? null : "Open its chat";
}

/**
 * The Roles & jobs page: the standing role — the orchestrator, a session that stays up, linked to
 * its chat with its live state, model, last activity and what it is doing; each source a scout watches; one row per
 * open ticket's watcher (its title opening the ticket's panel, its state, last success and model); and each job the
 * overlord runs on a timer, with when each comes next and how its last run ended — grouped by kind by default. The
 * section's own setting (`roles`, "Show Roles & jobs" in the settings' Panel section) still hides them; the page then
 * says so rather than drawing rows it was told not to. The subscription's usage is the shell's bar.
 */
export function RolesPage({
  snapshot,
  project,
  open,
  hrefOf,
  now,
  view,
  onView,
}: {
  readonly snapshot: Snapshot;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  const panel = snapshot;
  const vocab = panel.vocab;
  const on = shown(snapshot, "roles");
  const rows = on ? roleRows(panel) : [];
  const slots = on ? boardSlots(panel.status) : [];
  const title = word(vocab, "special-roles", { many: true, sentence: true });
  const list = useDataTable({
    columns: roleColumns({ now, vocab }),
    defaults: {
      // The page's own order is no change of the reader's: the View button stays unlit on it.
      sort: ROLES_VIEW.sort,
    },
    empty: {
      description: on
        ? `Each ${word(vocab, "scout")} watches a source for new work, and each job runs on a timer.`
        : `Show them again with "Show ${title}" in the Panel section of the settings.`,
      icon: <BriefcaseBusinessIcon />,
      title: on ? `No ${word(vocab, "special-roles", { many: true })} yet` : `${title} are off`,
    },
    groups: [{ id: "kind", label: "Kind" }],
    label: title,
    name: "roles",
    noun: (n) => word(vocab, "special-roles", { count: n }),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      // A session that stopped or stalled, a scout or job whose last run failed, or a failing or stale watcher asks for
      // the owner.
      attention: roleAttention,
      hint: (r) => roleHint(r, vocab),
      link: (r) => {
        const link = roleLink(r, project);
        return link === null ? null : { follow: () => open(link), href: hrefOf(link) };
      },
    },
    rows,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar.
      filterInView: true,
      searchLabel: `/ search ${word(vocab, "special-roles", { many: true })}`,
    },
    view,
  });
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <PageHeader title={title} toolbar={rows.length === 0 ? undefined : list.toolbar} />
        {list.body}
        <SlotBoard
          autoMerge={panel.status?.auto_merge ?? "no"}
          change={panel.status?.auto_merge_change ?? null}
          now={now}
          slots={slots}
        />
      </div>
    </WorkspacePage>
  );
}
