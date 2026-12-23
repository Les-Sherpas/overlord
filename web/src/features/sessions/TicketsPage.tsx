import type { Snapshot } from "@overlord/api/client/types.gen";
import { shown as flagOn } from "@overlord/api/snapshot";
import { type PanelLink, sessionLink } from "@overlord/core/panel/context";
import { attentionOf, pulseOf } from "@overlord/core/sessions/attention";
import type { PanelRow } from "@overlord/core/sessions/rows";
import { statusFlash, taskStatusKeyOf } from "@overlord/core/sessions/taskStatus";
import { useTicketsPage } from "@overlord/core/sessions/useTicketsPage";
import { waitContextOf } from "@overlord/core/sessions/waitSentence";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { ListTodoIcon } from "lucide-react";
import { lazy, Suspense, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ToggleGroup, ToggleGroupItem } from "@/components/atoms/ToggleGroup";
import { ErrorBoundary } from "@/components/organisms/ErrorBoundary";
import { PageHeader } from "@/components/organisms/PageHeader";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { usePanelFocus } from "@/features/table/panelParts";
import { useDataTable } from "@/features/table/useDataTable";
import { Alerts } from "@/features/workspace/Alerts";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { followInApp } from "@/lib/links";
import { useWidth } from "@/lib/useWidth";
import { panelColumns } from "./columns";
import type { TasksMode } from "./graph/graphStore";
import type { AtlasSelection } from "./graph/TaskAtlas";
import { Pulse } from "./Pulse";
import { TicketPanel } from "./TicketPanel";

const TaskAtlas = lazy(() => import("./graph/TaskAtlas"));

/** The table's view with nothing in its URL: the open tickets, then the closed ones (folded), in order. */
export const TICKETS_VIEW: View = {
  filters: {},
  group: "band",
  q: "",
  sort: [{ desc: false, id: "order" }],
};

/**
 * The Tasks page (`/tasks`): its header bar (the title and the table's toolbar), then the alerts, then one flat table
 * of the tickets: the open ones, what needs the eye first, then the closed ones, folded. No row is a session and none
 * names one: which session runs a ticket, and how sessions are reused, is machinery the logs keep. A ticket's row opens
 * its panel beside the table. Open asks are the Questions dock's: the page shows them only as each row's chip and the
 * summary bar's "asking you" count.
 */

export function TicketsPage({
  snapshot,
  project,
  open,
  hrefOf,
  now,
  readAt,
  view,
  onView,
  shown,
  hrefOfTicket,
  show,
  mode = "table",
  onMode,
  atlas,
}: {
  readonly snapshot: Snapshot;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly now: number;
  /** When `snapshot` was fetched, epoch ms: the alerts held then. */
  readonly readAt: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  /** The ticket whose panel is open, by slug; null when none is. */
  readonly shown: string | null;
  /** The page with the ticket `slug`'s panel open, as a link. */
  readonly hrefOfTicket: (slug: string) => string;
  /** Opens the ticket `slug`'s panel; null closes it. */
  readonly show: (slug: string | null) => void;
  readonly mode?: TasksMode;
  readonly onMode?: (mode: TasksMode) => void;
  readonly atlas?: AtlasSelection | undefined;
}) {
  const { alerts, asks, main, openRow, rows, vocab } = useTicketsPage(snapshot, shown, now);
  const chatLink = (name: string) => {
    const link = sessionLink(name, project);
    return { follow: () => open(link), href: hrefOf(link) };
  };
  const heading = useRef<HTMLHeadingElement>(null);
  const atlasInvoker = useRef<{ slug: string; anchor: HTMLAnchorElement } | null>(null);
  // Older daemons omit the section. A persisted off also wins over any URL or preference.
  const graphOn = flagOn(snapshot, "graph", false);
  const hasAtlas = graphOn && atlas !== undefined && onMode !== undefined;
  const graphShown = hasAtlas && mode === "graph";
  const [page, setPage] = useState<HTMLDivElement | null>(null);
  const width = useWidth(page);
  // The dock can narrow this page even on a desktop. Leave the shell's controls in the sticky header.
  const separateControls = hasAtlas && width !== null && width < 640;
  const peek = usePanelFocus({
    shown,
    drawn: openRow !== null,
    hrefOf: hrefOfTicket,
    returnTo: (slug) => {
      const invoker = atlasInvoker.current;
      if (invoker?.slug === slug && invoker.anchor.isConnected) return invoker.anchor;
      if (invoker?.slug === slug || graphShown) {
        return page?.querySelector<HTMLElement>("[data-atlas-search]") ?? null;
      }
      return undefined;
    },
    fallback: heading,
    sheet: useDockSheet(),
  });
  useEffect(() => {
    if (atlasInvoker.current?.slug !== shown) atlasInvoker.current = null;
  }, [shown]);
  const showTask = (slug: string, anchor: HTMLAnchorElement) => {
    atlasInvoker.current = { slug, anchor };
    show(slug);
  };
  const title = word(vocab, "ticket", { many: true, sentence: true });
  const tickets = word(vocab, "ticket", { many: true });
  const ticketLink = (slug: string) => ({ follow: () => show(slug), href: hrefOfTicket(slug) });
  // The watcher's progress behind its experimental flag, off unless the workspace turned it on: it covers the Progress
  // column and the panel's Progress fact and nothing else.
  const progress = flagOn(snapshot, "progress", false);
  const projectTitles = useMemo(
    () => new Map(snapshot.projects.map((p) => [p.key, p.title])),
    [snapshot.projects],
  );
  const waits = waitContextOf(rows, vocab, now);
  const list = useDataTable<PanelRow>({
    columns: panelColumns({
      asks,
      now,
      progress,
      projectTitles,
      ticketLink,
      vocab,
      waits,
    }),
    defaults: {
      folded: ["band:closed"],
      sort: TICKETS_VIEW.sort,
      // The ID is the ticket panel's fact and a copy control: a column the reader turns on, not one every row carries.
      hidden: ["id"],
    },
    empty: {
      action:
        main === null ? undefined : (
          <Button
            render={
              <a
                href={chatLink(main).href}
                onClick={(event) => followInApp(event, chatLink(main).follow)}
              />
            }
            variant="outline"
          >
            Open the {word(vocab, "main-session")}'s chat
          </Button>
        ),
      description: <>Ask the {word(vocab, "main-session")} in chat for what you want done.</>,
      icon: <ListTodoIcon />,
      title: `No ${tickets} yet`,
    },
    groups: [{ id: "band", label: "Open or closed" }],
    label: title,
    name: "tasks",
    noun: (n) => word(vocab, "ticket", { count: n }),
    onView,
    rowId: (r) => r.subject.slug,
    rowOptions: {
      current: shown,
      attention: attentionOf,
      flash: (r) => (r.from === undefined ? undefined : statusFlash(taskStatusKeyOf(r))),
      hint: () => "Show its panel",
      link: (r) => ticketLink(r.subject.slug),
    },
    rows,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar, the bell and the dock's button.
      filterInView: true,
      searchLabel: `/ search ${tickets}`,
    },
    view,
  });
  const switchView = hasAtlas ? (
    <ToggleGroup
      aria-label="View"
      onValueChange={(next) => {
        const m = next[0];
        if (m === "table" || m === "graph") {
          onMode(m);
        }
      }}
      size="sm"
      spacing={1}
      value={[mode]}
      variant="button"
    >
      <ToggleGroupItem value="graph">Atlas</ToggleGroupItem>
      <ToggleGroupItem value="table">Table</ToggleGroupItem>
    </ToggleGroup>
  ) : undefined;
  return (
    <WorkspacePage asks={asks} hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div
        className="flex min-w-0 flex-col gap-4 tabular-nums"
        ref={hasAtlas ? setPage : undefined}
      >
        <ItemSlot
          close={() => show(null)}
          kind="ticket"
          select={show}
          selected={openRow === null ? null : openRow.subject.slug}
          title={openRow === null ? "" : openRow.subject.title}
        >
          {openRow === null ? null : (
            <TicketPanel
              asks={asks}
              chatLink={openRow.subject.session === null ? null : chatLink(openRow.subject.session)}
              key={openRow.subject.slug}
              now={now}
              onClose={() => show(null)}
              ref={peek}
              progress={progress}
              row={openRow}
              waits={waits}
              ticketLink={ticketLink}
            />
          )}
        </ItemSlot>
        <PageHeader
          actions={separateControls ? undefined : switchView}
          headingRef={heading}
          title={title}
          toolbar={graphShown || separateControls ? undefined : list.toolbar}
        />
        {separateControls ? (
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            {switchView}
            {graphShown ? null : <div className="min-w-0 flex-[1_1_10rem]">{list.toolbar}</div>}
          </div>
        ) : null}
        <Alerts alerts={alerts} main={main} now={now} readAt={readAt} />
        {!graphShown && rows.length > 0 ? <Pulse pulse={pulseOf(rows)} vocab={vocab} /> : null}
        {graphShown ? null : list.body}
        {hasAtlas ? (
          <ErrorBoundary
            fallback={
              graphShown ? (
                <div className="space-y-2 py-4">
                  <p className="text-sm font-semibold" role="alert">
                    Dependency Atlas could not be displayed
                  </p>
                  <Button variant="quiet" onClick={() => onMode("table")}>
                    Open Table
                  </Button>
                </div>
              ) : null
            }
            key={JSON.stringify([project, atlas.owner])}
          >
            <Suspense fallback={graphShown ? <p role="status">Loading Dependency Atlas…</p> : null}>
              <TaskAtlas
                {...atlas}
                hrefOfTicket={hrefOfTicket}
                mode={mode}
                onTable={() => onMode("table")}
                project={project}
                projectTitles={projectTitles}
                showTask={showTask}
                snapshot={snapshot}
              />
            </Suspense>
          </ErrorBoundary>
        ) : null}
      </div>
    </WorkspacePage>
  );
}
