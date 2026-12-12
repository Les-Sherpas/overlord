import { Meter as MeterPrimitive } from "@base-ui/react/meter";
import type {
  Axis,
  ModelOverrideView,
  ProcessEntry,
  ProcessesView,
} from "@overlord/api/client/types.gen";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type PanelLink, sessionLink } from "@overlord/core/panel/context";
import { MIB_PER_GIB, MILLICORES_PER_CORE, poolMeter, SOURCE } from "@overlord/core/processes/pool";
import { queueCounts } from "@overlord/core/processes/queue";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { CpuIcon } from "lucide-react";
import { buttonVariants } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { PageHeader } from "@/features/shell/PageHeader";
import { useDataTable } from "@/features/table/DataTable";
import { TableEmpty } from "@/features/table/TableEmpty";
import { WorkspacePage } from "@/features/workspace/Page";
import { followInApp } from "@/lib/links";
import { processColumns } from "./columns";

/** The Processes page's view with nothing in its URL: running first, then the queue in its order. */
export const PROCESSES_VIEW: View = {
  filters: {},
  group: "state",
  q: "",
  sort: [{ desc: false, id: "place" }],
};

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
  const meter = poolMeter(axis, unit, word);
  return (
    <div className="flex min-w-32 flex-1 flex-col gap-1 sm:w-48 sm:flex-none">
      <Popover>
        <PopoverTrigger
          openOnHover={true}
          render={
            <button
              className="relative flex cursor-default items-baseline justify-between gap-2 rounded-sm text-left text-xs focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none max-sm:flex-col max-sm:items-start max-sm:gap-0 pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:top-1/2 pointer-coarse:after:h-11 pointer-coarse:after:-translate-y-1/2"
              type="button"
            />
          }
        >
          <span className="font-semibold tracking-wide text-muted-foreground uppercase">
            {label}
          </span>
          <span className="text-muted-foreground tabular-nums underline decoration-subtle-foreground decoration-dotted underline-offset-2">
            <span className="font-medium text-foreground">{meter.inUse}</span> {word} in use
          </span>
        </PopoverTrigger>
        <PopoverContent align="start" className="w-72 text-xs">
          <PopoverTitle className="text-xs">{label}</PopoverTitle>
          <p className="text-muted-foreground">{meter.breakdown}</p>
        </PopoverContent>
      </Popover>
      <MeterPrimitive.Root
        aria-label={`${label}: ${meter.inUse} of ${meter.usable} ${word} in use`}
        max={meter.max}
        min={0}
        value={meter.value}
      >
        <MeterPrimitive.Track className="block h-1.5 overflow-hidden rounded-[1px] bg-muted">
          <MeterPrimitive.Indicator
            className={cn("block h-full rounded-[1px]", meter.over ? "bg-warn" : "bg-primary")}
            style={{ width: `${meter.share * 100}%` }}
          />
        </MeterPrimitive.Track>
      </MeterPrimitive.Root>
      {/* A phone's meter is too narrow for the whole phrase on one line: what the budget is for stays for a screen reader. */}
      <span className="text-2xs text-muted-foreground tabular-nums">
        {meter.left} {word} left<span className="max-sm:sr-only"> for builds</span>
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
  const { running, queued, longRunning } = queueCounts(data.entries);
  const any = data.entries.length > 0;
  const list = useDataTable({
    columns: processColumns(now, project, { cancel, fallbacks, force, untrack }),
    // The page's own order is no change of the reader's: the View button stays unlit on it.
    defaultSort: PROCESSES_VIEW.sort,
    // On a phone the Filter button folds into View, so the title fits beside the toolbar.
    filterInView: true,
    empty: {
      description:
        "Builds, tests and linters agents start show here while they run, and wait here when the Mac has no room for them.",
      icon: <CpuIcon />,
      title: "Nothing running",
    },
    groups: [
      { id: "state", label: "State" },
      { id: "who", label: "Asked by" },
    ],
    label: "Processes",
    name: "processes",
    noun: (n) => (n === 1 ? "process" : "processes"),
    onView,
    rowId: (r) => r.id,
    // The session that asked, when it is this workspace's: its chat is the one place a process leads to.
    rowHint: (r) => (r.session !== null && r.workspace === project ? "Open its chat" : null),
    rowLink: (r) => {
      if (r.session === null || r.workspace !== project) {
        return null;
      }
      const link = sessionLink(r.session, project);
      return { follow: () => open(link), href: hrefOf(link) };
    },
    rows: data.entries,
    searchLabel: "/ search processes",
    view,
  });
  if (!data.enabled) {
    // The switch sits in the settings' Capacity section.
    const settings: PanelLink = { search: { project, section: "capacity" }, to: "/settings" };
    return (
      <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={NO_VOCAB}>
        <div className="flex min-h-full flex-col gap-4">
          <PageHeader title="Processes" toolbar={any ? list.toolbar : undefined} />
          {/* Services keep running while the queue is off: the card says so, and so does the list below it. */}
          <TableEmpty
            action={
              <a
                className={buttonVariants()}
                href={hrefOf(settings)}
                onClick={(event) => followInApp(event, () => open(settings))}
              >
                Turn on in Settings
              </a>
            }
            description="Agents run their builds, tests and linters at once, with no wait for room. Services keep running either way."
            icon={<CpuIcon />}
            title="The processing queue is off"
          />
          {data.entries.length > 0 ? list.body : null}
        </div>
      </WorkspacePage>
    );
  }
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={NO_VOCAB}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <PageHeader title="Processes" toolbar={any ? list.toolbar : undefined} />
        {/* The pool: the page's own facts, under the header's one line rather than in it. */}
        <section
          aria-label="Processing pool"
          className="flex flex-wrap items-end gap-x-6 gap-y-3 rounded-lg border bg-card px-4 py-3 sm:gap-x-8"
        >
          <p className="flex basis-full flex-col gap-0.5 text-sm sm:basis-auto sm:min-w-44">
            <span className="font-medium">
              {running} running · {queued} queued
              {longRunning > 0 ? ` · ${longRunning} long-running` : ""}
            </span>
            <span className="text-xs text-muted-foreground">
              {data.sessions} {word(NO_VOCAB, "session", { count: data.sessions })} working
            </span>
            {/* Where the numbers come from matters on a phone only when they could not be measured. */}
            <span
              className={cn(
                "text-2xs",
                data.source === "unsampled" ? "text-warn" : "text-muted-foreground max-sm:hidden",
              )}
            >
              {SOURCE[data.source]}
            </span>
          </p>
          <Meter axis={data.cpu} label="CPU" unit={MILLICORES_PER_CORE} word="cores" />
          <Meter axis={data.ram} label="Memory" unit={MIB_PER_GIB} word="GiB" />
        </section>
        {list.body}
      </div>
    </WorkspacePage>
  );
}
