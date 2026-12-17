import type {
  Axis,
  ModelOverrideView,
  ProcessEntry,
  ProcessesView,
} from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type PanelLink, sessionLink, ticketLink } from "@overlord/core/panel/context";
import {
  MIB_PER_GIB,
  MILLICORES_PER_CORE,
  poolMeter,
  sourceText,
} from "@overlord/core/processes/pool";
import { queueCounts, queueState, queueWords } from "@overlord/core/processes/queue";
import { queueText } from "@overlord/core/processes/queue.i18n";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { CpuIcon } from "lucide-react";
import { PageHeader } from "@/components/page/PageHeader";
import { TAP_BAND } from "@/components/tapTarget";
import { buttonVariants } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { TableEmpty } from "@/features/table/TableEmpty";
import { useDataTable } from "@/features/table/useDataTable";
import { followInApp, type InAppLink } from "@/lib/links";
import { processColumns } from "./columns";
import { processesPageText } from "./ProcessesPage.i18n";

/** The Processes page's view with nothing in its URL: running first, then the queue in its order. */
export const PROCESSES_VIEW: View = {
  filters: {},
  group: "state",
  q: "",
  sort: [{ desc: false, id: "place" }],
};

/** One line of a meter's breakdown: a term and its figure, the sums in bold. */
function BreakdownRow({
  label,
  value,
  strong = false,
}: {
  readonly label: string;
  readonly value: string;
  readonly strong?: boolean;
}) {
  return (
    <>
      <dt className={cn(strong ? "border-t pt-0.5 font-medium" : "text-muted-foreground")}>
        {label}
      </dt>
      <dd className={cn("text-right", strong && "border-t pt-0.5 font-medium")}>{value}</dd>
    </>
  );
}

/**
 * One axis of the pool, compact enough for the strip under the page header: what the Mac holds (measured when it can be,
 * each process counted once), against what it has beside macOS's reserve, and the room left for builds. Its heading
 * opens the breakdown (macOS's reserve, the rest of the Mac, the working sessions, the queue's builds) on hover or tap.
 * On a phone the heading's figure sits under its label, so two meters side by side never break "in use" apart.
 */
function Meter({
  label,
  axis,
  unit,
  word,
}: {
  readonly label: string;
  readonly axis: Axis;
  /** How many of the axis's own units (millicores, MiB) make one of `word`'s. */
  readonly unit: number;
  readonly word: string;
}) {
  const meter = poolMeter(axis, unit);
  return (
    <div className="flex min-w-32 flex-1 flex-col gap-1 sm:w-48 sm:flex-none">
      <Popover>
        <PopoverTrigger
          openOnHover={true}
          render={
            <button
              className={`relative flex cursor-default items-baseline justify-between gap-2 rounded-sm text-left text-xs focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none max-sm:flex-col max-sm:items-start max-sm:gap-0 ${TAP_BAND}`}
              type="button"
            />
          }
        >
          <span className="font-semibold tracking-wide text-muted-foreground uppercase">
            {label}
          </span>
          <span className="text-muted-foreground tabular-nums underline decoration-subtle-foreground decoration-dotted underline-offset-2">
            {processesPageText.rich("inUseOf", {
              b: (inner) => <span className="font-medium text-foreground">{inner}</span>,
              inUse: meter.inUse,
              rest: (inner) => <span className="max-sm:sr-only">{inner}</span>,
              usable: meter.usable,
              word,
            })}
          </span>
        </PopoverTrigger>
        <PopoverContent align="start" className="w-72 text-xs">
          <PopoverTitle className="text-xs">
            {processesPageText("inUseTitle", {
              inUse: meter.inUse,
              label,
              usable: meter.usable,
              word,
            })}
          </PopoverTitle>
          <dl className="grid grid-cols-[1fr_auto] gap-x-4 gap-y-0.5 tabular-nums">
            {meter.parts.map((row) => (
              <BreakdownRow key={row.label} {...row} />
            ))}
            <BreakdownRow label={processesPageText("inUse")} strong={true} value={meter.inUse} />
            {meter.budget.map((row) => (
              <BreakdownRow key={row.label} {...row} />
            ))}
            <BreakdownRow label={processesPageText("usable")} strong={true} value={meter.usable} />
            <BreakdownRow label={processesPageText("leftForBuilds")} value={meter.left} />
          </dl>
          {meter.note === null ? null : <p className="text-muted-foreground">{meter.note}</p>}
        </PopoverContent>
      </Popover>
      {/* A native meter for a screen reader (Base UI's appends a hidden "x" that one reads out as the meter's content);
          the bar is drawn beside it, hidden from the reader. */}
      <meter
        aria-label={label}
        aria-valuetext={processesPageText("inUseOfPlain", {
          inUse: meter.inUse,
          usable: meter.usable,
          word,
        })}
        className="sr-only"
        max={meter.max}
        min={0}
        value={Math.min(meter.value, meter.max)}
      />
      <div aria-hidden="true" className="block h-1.5 overflow-hidden rounded-[1px] bg-muted">
        <div
          className={cn("block h-full rounded-[1px]", meter.over ? "bg-warn" : "bg-primary")}
          style={{ width: `${meter.share * 100}%` }}
        />
      </div>
      {/* A phone's meter is too narrow for the whole phrase on one line: what the budget is for stays for a screen reader. */}
      <span className="text-2xs text-muted-foreground tabular-nums">
        {processesPageText.rich("leftForBuildsOf", {
          left: meter.left,
          unit: (inner) => <span className="max-sm:sr-only">{inner}</span>,
          word,
        })}
      </span>
    </div>
  );
}

/**
 * The Processes page: under its one-line header, this Mac's processing pool (what runs and waits, then CPU and memory
 * in use against the budget it leaves to builds), then every process sessions asked to run: running first, then the
 * queue in the order it is admitted, each with who asked, the command, its ticket, its load and a cancel.
 */
export function ProcessesPage({
  data,
  project,
  now,
  view,
  onView,
  open,
  hrefOf,
  cancel,
  force,
  untrack,
  fallbacks = new Map(),
}: {
  readonly data: ProcessesView;
  readonly project: string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly cancel: (entry: ProcessEntry) => void;
  /** Runs a queued process now, over the pool's budget. */
  readonly force: (entry: ProcessEntry) => void;
  /** Stop tracking a process: free its slot without killing it. */
  readonly untrack: (entry: ProcessEntry) => void;
  /** The sessions on the provider fallback right now, by name: the queue says so under the one that asked. */
  readonly fallbacks?: ReadonlyMap<string, ModelOverrideView>;
}) {
  const { running, queued, services, untracked } = queueCounts(data.entries);
  const words = queueWords(queueState(data.entries, data.held, now));
  const any = data.entries.length > 0;
  // The session that asked, when it is this workspace's: its chat is the one place a process leads to.
  const chatOf = (r: ProcessEntry): InAppLink | null => {
    if (r.session === null || r.workspace !== project) {
      return null;
    }
    const link = sessionLink(r.session, project);
    return { follow: () => open(link), href: hrefOf(link) };
  };
  // The ticket the process runs for, when it is this workspace's: its panel beside the Tasks table, as a Tasks row opens it.
  const taskOf = (r: ProcessEntry): InAppLink | null => {
    if (r.ticket === null || r.workspace !== project) {
      return null;
    }
    const link = ticketLink(r.ticket.slug, project);
    return { follow: () => open(link), href: hrefOf(link) };
  };
  const list = useDataTable({
    columns: processColumns(now, project, { cancel, chatOf, fallbacks, force, taskOf, untrack }),
    defaults: {
      // The page's own order is no change of the reader's: the View button stays unlit on it.
      sort: PROCESSES_VIEW.sort,
    },
    empty: {
      description: processesPageText("emptyDescription"),
      icon: <CpuIcon />,
      title: processesPageText("emptyTitle"),
    },
    groups: [
      { id: "state", label: processesPageText("state") },
      { id: "who", label: processesPageText("askedBy") },
    ],
    label: processesPageText("title"),
    name: "processes",
    noun: (n) => processesPageText("noun", { n }),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      // The session that asked, when it is this workspace's: its chat is the one place a process leads to.
      hint: (r) => (chatOf(r) === null ? null : processesPageText("openChat")),
      link: chatOf,
    },
    rows: data.entries,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar.
      filterInView: true,
      searchLabel: processesPageText("search"),
    },
    view,
  });
  if (!data.enabled) {
    // The switch sits in the settings' Host section.
    const settings: PanelLink = { search: { project, section: "host" }, to: "/settings" };
    return (
      <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={NO_VOCAB}>
        <div className="flex min-h-full flex-col gap-4">
          <PageHeader title={processesPageText("title")} toolbar={any ? list.toolbar : undefined} />
          {/* Services keep running while the queue is off: the card says so, and so does the list below it. */}
          <TableEmpty
            action={
              <a
                className={buttonVariants()}
                href={hrefOf(settings)}
                onClick={(event) => followInApp(event, () => open(settings))}
              >
                {processesPageText("turnOn")}
              </a>
            }
            description={processesPageText("offDescription")}
            icon={<CpuIcon />}
            title={processesPageText("offTitle")}
          />
          {data.entries.length > 0 ? list.body : null}
        </div>
      </WorkspacePage>
    );
  }
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={NO_VOCAB}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <PageHeader title={processesPageText("title")} toolbar={any ? list.toolbar : undefined} />
        {/* The pool: the page's own facts, under the header's one line rather than in it. */}
        <section
          aria-label={processesPageText("pool")}
          className="flex flex-wrap items-end gap-x-6 gap-y-3 rounded-lg border bg-card px-4 py-3 sm:gap-x-8"
        >
          <div className="flex basis-full flex-col gap-0.5 text-sm sm:basis-auto sm:min-w-44">
            <p className="flex flex-col gap-0.5" role="status">
              <span className="font-medium">
                {[
                  queueText("running", { n: running }),
                  queueText("queued", { n: queued }),
                  ...(services > 0 ? [queueText("services", { n: services })] : []),
                  ...(untracked > 0 ? [queueText("uncounted", { n: untracked })] : []),
                ].join(" · ")}
              </span>
              {words.held === null ? null : (
                <span className="text-xs font-medium text-warn">{words.held}</span>
              )}
            </p>
            {words.head === null ? null : (
              <span className="text-xs text-muted-foreground">{words.head}</span>
            )}
            <span className="text-xs text-muted-foreground">
              {processesPageText("sessionsWorking", {
                n: data.sessions,
                sessions: word(NO_VOCAB, "session", { count: data.sessions }),
              })}
            </span>
            {/* Where the numbers come from matters on a phone only when they could not be measured. */}
            <span
              className={cn(
                "text-2xs",
                data.source === "unsampled" ? "text-warn" : "text-muted-foreground max-sm:hidden",
              )}
            >
              {sourceText(data.source)}
            </span>
          </div>
          <Meter
            axis={data.cpu}
            label={processesPageText("cpu")}
            unit={MILLICORES_PER_CORE}
            word={processesPageText("cores")}
          />
          <Meter
            axis={data.ram}
            label={processesPageText("memory")}
            unit={MIB_PER_GIB}
            word={processesPageText("gib")}
          />
        </section>
        {list.body}
      </div>
    </WorkspacePage>
  );
}
