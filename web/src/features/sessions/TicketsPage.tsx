import type { Snapshot } from "@overlord/api/client/types.gen";
import { shown as flagOn } from "@overlord/api/snapshot";
import { type PanelLink, sessionLink } from "@overlord/core/panel/context";
import { attentionOf, type PulseClass, pulseOf } from "@overlord/core/sessions/attention";
import type { PanelRow } from "@overlord/core/sessions/rows";
import { type GraphGroup, taskGraphOf } from "@overlord/core/sessions/taskGraph";
import { statusFlash, taskStatusKeyOf } from "@overlord/core/sessions/taskStatus";
import { useTicketsPage } from "@overlord/core/sessions/useTicketsPage";
import type { View } from "@overlord/core/table/view";
import { waitContextOf } from "@overlord/core/sessions/waitSentence";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { ListTodoIcon } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ToggleGroup, ToggleGroupItem } from "@/components/atoms/ToggleGroup";
import { PageHeader } from "@/components/organisms/PageHeader";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { usePanelFocus } from "@/features/table/panelParts";
import { useDataTable } from "@/features/table/useDataTable";
import { Alerts } from "@/features/workspace/Alerts";
import { Asks } from "@/features/workspace/Asks";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { followInApp } from "@/lib/links";
import { useMediaQuery } from "@/lib/media";
import { useReducedMotion } from "@/lib/motion";
import { useIsMobile } from "@/lib/useIsMobile";
import { panelColumns } from "./columns";
import { GraphGroupBy, GraphLegend } from "./graph/GraphChrome";
import { readGroup, type TasksMode, writeGroup } from "./graph/graphStore";
import { TaskGraphView } from "./graph/TaskGraphView";
import { Pulse } from "./Pulse";
import { TicketPanel } from "./TicketPanel";

/** The table's view with nothing in its URL: the open tickets, then the closed ones (folded), in order. */
export const TICKETS_VIEW: View = {
  filters: {},
  group: "band",
  q: "",
  sort: [{ desc: false, id: "order" }],
};

/**
 * The Tasks page (`/tasks`): its header bar (the title and the table's toolbar), then what is the user's own (the main
 * session's asks, the alerts), then one flat table of the tickets: the open ones, what needs
 * the eye first, then the closed ones, folded. No row is a session and none names one: which session runs a ticket, and
 * how sessions are reused, is machinery the logs keep. A ticket's row opens its panel beside the table. A opens the main
 * session's oldest ask; when the last one is answered, "No asks left" is said aloud.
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
  /** Which view shows: the table, or the graph. */
  readonly mode?: TasksMode;
  /** Switches the view; absent where the page has no Graph view to offer. */
  readonly onMode?: (mode: TasksMode) => void;
}) {
  const { alerts, announcement, asks, main, mainAsks, openRow, rows, vocab } = useTicketsPage(
    snapshot,
    shown,
    now,
  );
  // A phone has no use for a key hint.
  const coarse = useMediaQuery("(pointer: coarse)");
  const chatLink = (name: string) => {
    const link = sessionLink(name, project);
    return { follow: () => open(link), href: hrefOf(link) };
  };
  const heading = useRef<HTMLHeadingElement>(null);
  const peek = usePanelFocus({
    shown,
    drawn: openRow !== null,
    hrefOf: hrefOfTicket,
    fallback: heading,
    sheet: useDockSheet(),
  });
  const title = word(vocab, "ticket", { many: true, sentence: true });
  const tickets = word(vocab, "ticket", { many: true });
  const ticketLink = (slug: string) => ({ follow: () => show(slug), href: hrefOfTicket(slug) });
  // The watcher's progress behind its experimental flag, off unless the workspace turned it on: it covers the Progress
  // column and the panel's Progress fact and nothing else.
  const progress = flagOn(snapshot, "progress", false);
  // The Graph view behind its experimental flag: off hides the Table | Graph switch and draws the table, whatever mode
  // the URL or the stored preference asks for.
  const graphOn = flagOn(snapshot, "graph", false);
  const phone = useIsMobile();
  const reduced = useReducedMotion();
  const graph = useMemo(() => taskGraphOf(snapshot, rows), [snapshot, rows]);
  const [storedGroup, setStoredGroup] = useState<GraphGroup | null>(() => readGroup(project));
  // Project is the default once the API serves it; Repository until then.
  const group: GraphGroup =
    storedGroup !== null && (storedGroup !== "project" || graph.hasProjects)
      ? storedGroup
      : graph.hasProjects
        ? "project"
        : "repo";
  const [lit, setLit] = useState<PulseClass | null>(null);
  const graphShown = graphOn && mode === "graph" && rows.length > 0;
  const waits = waitContextOf(rows, vocab, now);
  const list = useDataTable<PanelRow>({
    columns: panelColumns({
      asks,
      now,
      progress,
      projectTitles: graph.projectTitles,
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
  return (
    <WorkspacePage asks={asks} hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div className={cn("flex flex-col gap-4 tabular-nums", graphShown && "min-h-full")}>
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
          actions={
            onMode === undefined || !graphOn ? undefined : (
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
                <ToggleGroupItem value="table">Table</ToggleGroupItem>
                <ToggleGroupItem value="graph">Graph</ToggleGroupItem>
              </ToggleGroup>
            )
          }
          headingRef={heading}
          title={title}
          toolbar={list.toolbar}
        />
        <p aria-live="polite" className="sr-only">
          {announcement}
        </p>
        <Asks asks={mainAsks} shortcut={!coarse} />
        <Alerts alerts={alerts} main={main} now={now} readAt={readAt} />
        {rows.length === 0 ? null : (
          <Pulse
            end={graphShown ? <GraphLegend vocab={vocab} /> : undefined}
            lit={graphShown ? lit : undefined}
            middle={
              graphShown ? (
                <GraphGroupBy
                  group={group}
                  hasProjects={graph.hasProjects}
                  onGroup={(g) => {
                    writeGroup(project, g);
                    setStoredGroup(g);
                  }}
                />
              ) : undefined
            }
            onLight={graphShown ? (c) => setLit(lit === c ? null : c) : undefined}
            pulse={pulseOf(rows)}
            vocab={vocab}
          />
        )}
        {graphShown ? (
          <TaskGraphView
            graph={graph}
            group={group}
            waits={waits}
            lit={lit}
            onLit={setLit}
            onPin={show}
            phone={phone}
            pinned={shown}
            reduced={reduced}
            vocab={vocab}
            workspace={project}
          />
        ) : (
          list.body
        )}
      </div>
    </WorkspacePage>
  );
}
