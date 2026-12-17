import type { Snapshot } from "@overlord/api/client/types.gen";
import { shown as flagOn } from "@overlord/api/snapshot";
import { type PanelLink, sessionLink } from "@overlord/core/panel/context";
import { attentionOf, pulseOf } from "@overlord/core/sessions/attention";
import { type PanelRow, stateShape } from "@overlord/core/sessions/rows";
import { shapeTone } from "@overlord/core/sessions/tag";
import { useTicketsPage } from "@overlord/core/sessions/useTicketsPage";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { ListTodoIcon } from "lucide-react";
import { useRef } from "react";
import { PageHeader } from "@/components/page/PageHeader";
import { Button } from "@/components/ui/button";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { usePanelFocus } from "@/features/table/panelParts";
import { useDataTable } from "@/features/table/useDataTable";
import { Alerts } from "@/features/workspace/Alerts";
import { Asks } from "@/features/workspace/Asks";
import { followInApp } from "@/lib/links";
import { useMediaQuery } from "@/lib/media";
import { panelColumns } from "./columns";
import { Pulse } from "./Pulse";
import { TicketPanel } from "./TicketPanel";
import { ticketsPageText } from "./TicketsPage.i18n";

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
  view,
  onView,
  shown,
  hrefOfTicket,
  show,
}: {
  readonly snapshot: Snapshot;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  /** The ticket whose panel is open, by slug; null when none is. */
  readonly shown: string | null;
  /** The page with the ticket `slug`'s panel open, as a link. */
  readonly hrefOfTicket: (slug: string) => string;
  /** Opens the ticket `slug`'s panel; null closes it. */
  readonly show: (slug: string | null) => void;
}) {
  const { alerts, announcement, asks, changes, main, mainAsks, openRow, rows, vocab } =
    useTicketsPage(snapshot, shown);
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
  const list = useDataTable<PanelRow>({
    columns: panelColumns({ asks, now, progress, ticketLink, vocab }),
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
            {ticketsPageText("openChat", { main: word(vocab, "main-session") })}
          </Button>
        ),
      description: ticketsPageText("emptyDescription", { main: word(vocab, "main-session") }),
      icon: <ListTodoIcon />,
      title: ticketsPageText("emptyTitle", { tickets }),
    },
    groups: [{ id: "band", label: ticketsPageText("band") }],
    label: title,
    name: "tasks",
    noun: (n) => word(vocab, "ticket", { count: n }),
    onView,
    rowId: (r) => r.subject.slug,
    rowOptions: {
      current: shown,
      attention: attentionOf,
      flash: (r) => (r.from === undefined ? undefined : shapeTone(stateShape(r))),
      hint: () => ticketsPageText("showPanel"),
      link: (r) => ticketLink(r.subject.slug),
    },
    rows,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar, the bell and the dock's button.
      filterInView: true,
      searchLabel: ticketsPageText("search", { tickets }),
    },
    view,
  });
  return (
    <WorkspacePage
      asks={asks}
      hrefOf={hrefOf}
      open={open}
      project={project}
      queue={mainAsks}
      vocab={vocab}
    >
      <div className="flex flex-col gap-4 tabular-nums">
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
              from={changes.get(openRow.subject.slug)}
              progress={progress}
              row={openRow}
              ticketLink={ticketLink}
            />
          )}
        </ItemSlot>
        <PageHeader headingRef={heading} title={title} toolbar={list.toolbar} />
        <p aria-live="polite" className="sr-only">
          {announcement}
        </p>
        <Asks asks={mainAsks} shortcut={!coarse} />
        <Alerts alerts={alerts} main={main} />
        {rows.length === 0 ? null : <Pulse pulse={pulseOf(rows)} vocab={vocab} />}
        {list.body}
      </div>
    </WorkspacePage>
  );
}
