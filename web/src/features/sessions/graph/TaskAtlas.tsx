import type { Snapshot } from "@overlord/api/client/types.gen";
import { capitalise } from "@overlord/core/text";
import { word } from "@overlord/core/vocab";
import {
  ArrowRightIcon,
  HourglassIcon,
  SearchIcon,
  SquareIcon,
  TriangleAlertIcon,
} from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { usePageKeys } from "@/lib/keys";
import { AtlasEvidence } from "./AtlasEvidence";
import { AtlasMap, type AtlasMeter, nodeTitle, SCENE_EDGES, SCENE_NODES } from "./AtlasMap";
import {
  type AtlasNode,
  type AtlasRegion,
  type AtlasSnapshot,
  atlasChecks,
  atlasIndex,
  atlasTrace,
} from "./atlasIndex";
import type { TasksMode } from "./graphStore";
import { useAtlasRead } from "./useAtlasRead";

export type AtlasSelection = {
  readonly owner: string;
  readonly trace: string | undefined;
  readonly onTrace: (key: string | undefined) => void;
};

type TaskAtlasProps = AtlasSelection & {
  readonly project: string;
  readonly projectTitles: ReadonlyMap<string, string>;
  readonly mode: TasksMode;
  readonly onTable: () => void;
  readonly snapshot: Snapshot;
  readonly hrefOfTicket: (slug: string) => string;
  readonly showTask: (slug: string, anchor: HTMLAnchorElement) => void;
};

const INDEX_PAGE = 20;

export default function TaskAtlas(props: TaskAtlasProps) {
  const read = useAtlasRead(props.project, props.owner);
  const [tableExpanded, setTableExpanded] = useState(false);
  const graph = props.mode === "graph";
  const workspaceName = word(props.snapshot.vocab, "workspace", { sentence: true });
  const taskNames = word(props.snapshot.vocab, "ticket", { many: true });
  const view =
    read.result?.kind === "snapshot" && read.result.tasks.length > 0 ? (
      <AtlasWorkspace
        {...props}
        atlas={read.result}
        captured={read.ownerSnapshot}
        stale={read.stale}
        retry={() => void read.retry()}
      />
    ) : (
      <div className="space-y-2 py-4" role="status">
        <p className="text-sm font-semibold">
          {read.loading
            ? "Loading Dependency Atlas…"
            : read.result?.kind === "over_limit" && !read.stale
              ? `${workspaceName} exceeds the Atlas limit`
              : read.result?.kind === "snapshot" && !read.stale
                ? `No open ${taskNames} in this ${workspaceName.toLocaleLowerCase()}`
                : "Dependency Atlas unavailable"}
        </p>
        <p className="max-w-prose text-sm text-muted-foreground">
          {read.loading
            ? `Reading ${taskNames} and recorded dependencies.`
            : read.result?.kind === "snapshot" && !read.stale
              ? `Closed ${taskNames} remain available in Table.`
              : `Dependency evidence could not be displayed. Use Table to find and open ${taskNames}.`}
        </p>
        <div className="flex gap-2">
          {!read.loading && (read.stale || read.result?.kind === "unavailable") ? (
            <Button variant="outline" onClick={() => void read.retry()}>
              Retry
            </Button>
          ) : null}
          {graph ? (
            <Button variant="quiet" onClick={props.onTable}>
              Open Table
            </Button>
          ) : null}
        </div>
      </div>
    );
  if (!graph) {
    const expanded = tableExpanded || props.trace !== undefined;
    return (
      <section className="min-w-0 border-t border-border pt-2">
        <Button
          aria-expanded={expanded}
          size="dense"
          variant="quiet"
          onClick={() => {
            if (expanded) props.onTrace(undefined);
            setTableExpanded(!expanded);
          }}
        >
          Dependencies
        </Button>
        {expanded ? view : null}
      </section>
    );
  }
  return (
    <section className="min-w-0 space-y-3" aria-label="Dependency Atlas">
      <h2 className="text-lg font-semibold">Dependency Atlas</h2>
      {view}
    </section>
  );
}

type WorkspaceProps = TaskAtlasProps & {
  readonly atlas: AtlasSnapshot;
  readonly captured: Snapshot | undefined;
  readonly stale: boolean;
  readonly retry: () => void;
};

function AtlasWorkspace({
  atlas,
  captured,
  stale,
  retry,
  projectTitles,
  snapshot,
  ...props
}: WorkspaceProps) {
  const graph = props.mode === "graph";
  const index = useMemo(() => atlasIndex(atlas), [atlas]);
  const { task: taskTerm, workspace: workspaceTerm } = atlas.vocab;
  const taskLabel = capitalise(taskTerm.one);
  const searchLabel = `Find a ${taskTerm.one} or blockage`;
  const [query, setQuery] = useState("");
  const [page, setPage] = useState(0);
  const [regionKey, setRegion] = useState<string>();
  const [zoom, setZoom] = useState(1);
  const [focusKey, setFocus] = useState<string>();
  const [indexOpen, setIndexOpen] = useState(false);
  const search = useRef<HTMLInputElement>(null);
  const evidenceId = useId();
  const region = index.regions.find((entry) => entry.key === regionKey);
  const candidate =
    props.trace === undefined
      ? undefined
      : index.nodes.get(props.trace.slice(props.trace.indexOf(":") + 1));
  const selected =
    candidate !== undefined && props.trace === `${candidate.kind}:${candidate.key}`
      ? candidate
      : undefined;
  const trace = useMemo(() => selected && atlasTrace(index, selected.key), [index, selected]);
  const traced = useMemo(
    () =>
      trace && selected
        ? new Set([selected.key, ...trace.upstream, ...trace.downstream])
        : new Set<string>(),
    [selected, trace],
  );
  const showIndex = indexOpen || !graph;
  const select = (node: AtlasNode) => props.onTrace(`${node.kind}:${node.key}`);
  const clear = () => props.onTrace(undefined);
  const chooseFromIndex = (node: AtlasNode) => {
    select(node);
    if (graph) {
      setRegion(index.regions.find((entry) => entry.nodes.includes(node.key))?.key);
      setFocus(node.key);
    }
  };
  usePageKeys("/", () => search.current?.focus());
  useEffect(() => {
    if (
      props.trace !== undefined &&
      !selected &&
      !stale &&
      document.activeElement === document.body
    ) {
      search.current?.focus({ preventScroll: true });
    }
  }, [props.trace, selected, stale]);
  const hits = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    return [...index.nodes.values()].filter(
      (node) =>
        !needle ||
        [nodeTitle(node), node.kind === "task" ? node.record.display_id : node.record.case].some(
          (value) => value?.toLocaleLowerCase().includes(needle),
        ),
    );
  }, [index, query]);
  const currentPage = Math.min(page, Math.max(0, Math.ceil(hits.length / INDEX_PAGE) - 1));
  const waiting = useMemo(
    () =>
      new Set(
        atlas.relationships
          .filter(
            (edge) =>
              !edge.quarantined &&
              !index.cycleByTask.has(edge.prerequisite) &&
              !index.cycleByTask.has(edge.waiter),
          )
          .map((edge) => edge.waiter),
      ),
    [atlas, index],
  );
  const meters = useMemo(() => {
    const result = new Map<string, AtlasMeter[]>();
    if (captured === undefined || stale) return result;
    for (const [source, relationships] of index.downstream) {
      if (index.nodes.get(source)?.kind !== "blockage") continue;
      const verified = new Map<AtlasMeter["kind"], AtlasMeter | null>();
      for (const relation of relationships) {
        if (relation.quarantined || index.cycleByTask.has(relation.waiter)) continue;
        for (const binding of relation.bindings) {
          for (const sample of atlasChecks(binding, atlas.workspace, captured, snapshot)) {
            const previous = verified.get(sample.kind);
            // No aggregation: repeated bindings may cite the same observation, but conflicting observations stay in evidence.
            if (previous === undefined) verified.set(sample.kind, sample);
            else if (previous?.checks !== sample.checks) verified.set(sample.kind, null);
          }
        }
      }
      const samples = [...verified.values()].filter((sample) => sample !== null);
      if (samples.length > 0) result.set(source, samples);
    }
    return result;
  }, [atlas.workspace, captured, index, snapshot, stale]);
  const label = (entry: AtlasRegion) =>
    entry.projects.length === 0
      ? entry.edges.length === 0
        ? "Independent work"
        : "Unfiled dependencies"
      : entry.projects.map((key) => projectTitles.get(key) ?? key).join(" · ");
  const regions = region ? [region] : index.regions;
  const detailed =
    regions.reduce((total, entry) => total + entry.nodes.length, 0) <= SCENE_NODES &&
    regions.reduce((total, entry) => total + entry.edges.length, 0) <= SCENE_EDGES;
  let focused: AtlasRegion | undefined;
  if (
    !detailed &&
    region &&
    selected &&
    trace &&
    traced.has(selected.key) &&
    region.nodes.includes(selected.key)
  ) {
    const visible = new Set([selected.key]);
    // Start at the selection and then prefer actual incident pairs. Omitted nodes remain in the trace and the reader.
    for (const edge of trace.relationships) {
      if (edge.prerequisite !== selected.key && edge.waiter !== selected.key) continue;
      if (visible.size === SCENE_NODES) break;
      visible.add(edge.prerequisite === selected.key ? edge.waiter : edge.prerequisite);
    }
    for (const key of traced) {
      if (visible.size === SCENE_NODES) break;
      visible.add(key);
    }
    focused = {
      ...region,
      nodes: [...visible].sort(),
      edges: trace.relationships
        .filter((edge) => visible.has(edge.prerequisite) && visible.has(edge.waiter))
        .slice(0, SCENE_EDGES),
    };
  }
  const plans = graph
    ? regions.slice(0, SCENE_NODES).map((entry) => ({
        drawn: detailed || focused !== undefined,
        label: label(entry),
        region: focused ?? entry,
        canOpen: region === undefined,
      }))
    : [];
  const unshown = index.regions.length - plans.length;
  return (
    <div className="min-w-0 space-y-3">
      <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-2 text-xs text-muted-foreground">
        <p>
          {atlas.tasks.length} {atlas.tasks.length === 1 ? taskTerm.one : taskTerm.many} ·{" "}
          {atlas.blockages.length} {atlas.blockages.length === 1 ? "blockage" : "blockages"}
          {atlas.coverage === "partial" || index.cycles.length > 0 ? (
            <span className="ml-2 inline-flex items-center gap-1 text-warn">
              <TriangleAlertIcon aria-hidden="true" className="size-3" />
              Partial scope
            </span>
          ) : null}
        </p>
        {graph ? (
          <p className="flex flex-wrap gap-3">
            <span className="inline-flex items-center gap-1">
              <SquareIcon aria-hidden="true" className="size-3" />
              {taskLabel}
            </span>
            <span className="inline-flex items-center gap-1">
              <HourglassIcon aria-hidden="true" className="size-3" />
              Blockage
            </span>
            <span className="inline-flex items-center gap-1">
              <ArrowRightIcon aria-hidden="true" className="size-3" />
              Prerequisite → waiter
            </span>
          </p>
        ) : null}
      </div>
      {stale ? (
        <div className="flex flex-wrap items-baseline gap-2">
          <p className="text-sm text-warn" role="status">
            Stale · last read{" "}
            <time dateTime={atlas.as_of}>{new Date(atlas.as_of).toLocaleString()}</time>. Reach is
            as of that read; source actions are paused.
          </p>
          <Button size="dense" variant="quiet" onClick={retry}>
            Retry
          </Button>
        </div>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <div className="relative w-full max-w-80">
          <SearchIcon
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground"
          />
          <Input
            aria-label={searchLabel}
            className="pl-8"
            onFocus={() => setIndexOpen(true)}
            onChange={(event) => {
              setQuery(event.target.value);
              setPage(0);
              setIndexOpen(true);
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape" && graph) {
                setIndexOpen(false);
                setQuery("");
              }
            }}
            placeholder={searchLabel}
            data-atlas-search=""
            ref={search}
            value={query}
          />
        </div>
        {graph ? (
          <Button
            size="dense"
            variant="quiet"
            aria-expanded={showIndex}
            onClick={() => setIndexOpen(!indexOpen)}
          >
            Index
          </Button>
        ) : null}
        {graph && (detailed || focused !== undefined) ? (
          <Button
            size="dense"
            variant="quiet"
            aria-pressed={zoom > 1}
            onClick={() => setZoom(zoom === 1 ? 1.25 : 1)}
          >
            Zoom in
          </Button>
        ) : null}
        {graph && (region || zoom > 1) ? (
          <Button
            size="dense"
            variant="quiet"
            onClick={() => {
              setRegion(undefined);
              setFocus(undefined);
              setZoom(1);
            }}
          >
            Fit overview
          </Button>
        ) : null}
      </div>
      {showIndex ? (
        <div className="space-y-2 border-y border-border py-2">
          {graph ? null : (
            <p className="text-xs text-muted-foreground">
              Search includes all authorized {taskTerm.many} and blockages, independent of the
              table’s filters.
            </p>
          )}
          {hits.length === 0 ? (
            <p className="text-sm text-muted-foreground">
              No matching {taskTerm.many} or blockages.
            </p>
          ) : (
            <ul className="grid gap-x-2 gap-y-1 sm:grid-cols-2 lg:grid-cols-3">
              {hits.slice(currentPage * INDEX_PAGE, (currentPage + 1) * INDEX_PAGE).map((node) => (
                <li className="min-w-0" key={node.key}>
                  <Button
                    aria-pressed={node.key === selected?.key}
                    className="flex min-h-11 w-full min-w-0 justify-start gap-2 text-left whitespace-normal"
                    size="dense"
                    variant="quiet"
                    onClick={() => chooseFromIndex(node)}
                  >
                    {node.kind === "task" ? (
                      <SquareIcon aria-hidden="true" />
                    ) : (
                      <HourglassIcon aria-hidden="true" />
                    )}
                    <span className="min-w-0 [overflow-wrap:anywhere]">
                      {nodeTitle(node)}
                      <span className="text-muted-foreground">
                        {" · "}
                        {node.kind === "task" ? (node.record.display_id ?? taskLabel) : "Blockage"}
                      </span>
                    </span>
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {hits.length > INDEX_PAGE ? (
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <Button
                disabled={currentPage === 0}
                onClick={() => setPage(currentPage - 1)}
                size="dense"
                variant="quiet"
              >
                Previous
              </Button>
              <span>
                {currentPage * INDEX_PAGE + 1}–
                {Math.min((currentPage + 1) * INDEX_PAGE, hits.length)} of {hits.length}
              </span>
              <Button
                disabled={(currentPage + 1) * INDEX_PAGE >= hits.length}
                onClick={() => setPage(currentPage + 1)}
                size="dense"
                variant="quiet"
              >
                Next
              </Button>
            </div>
          ) : null}
        </div>
      ) : null}
      {graph && !region && plans.length > 1 ? (
        <fieldset
          className="flex flex-wrap gap-1"
          aria-label={`${capitalise(workspaceTerm.one)} regions`}
        >
          {plans.slice(0, 8).map((entry) => (
            <Button
              className="max-w-full"
              key={entry.region.key}
              onClick={() => setRegion(entry.region.key)}
              size="dense"
              variant="quiet"
            >
              <span className="truncate">{entry.label}</span> {entry.region.nodes.length}
            </Button>
          ))}
          {plans.length > 8 ? (
            <span className="self-center text-xs text-muted-foreground">
              +{plans.length - 8} more below
            </span>
          ) : null}
        </fieldset>
      ) : null}
      <div className="flex min-h-11 flex-wrap items-center justify-between gap-2 border-y border-border text-sm">
        <p className="min-w-0 [overflow-wrap:anywhere]" role="status">
          {selected && trace ? (
            <>
              <span className="font-semibold">{nodeTitle(selected)}</span> · {trace.direct.size}{" "}
              direct / {trace.downstream.size - trace.direct.size} further
              {trace.partial ? " · Partial scope" : ""}
            </>
          ) : props.trace !== undefined ? (
            "This trace is not available in the current sample."
          ) : (
            `Select a ${taskTerm.one} or blockage to trace.`
          )}
        </p>
        {props.trace !== undefined ? (
          <div className="flex items-center gap-1">
            {selected ? (
              <Button
                size="dense"
                variant="quiet"
                onClick={() => document.getElementById(evidenceId)?.focus()}
              >
                Evidence
              </Button>
            ) : null}
            <Button
              size="dense"
              variant="quiet"
              onClick={() => {
                clear();
                search.current?.focus({ preventScroll: true });
              }}
            >
              Clear trace
            </Button>
          </div>
        ) : null}
      </div>
      {graph ? (
        <>
          {atlas.relationships.length === 0 ? (
            <p className="text-sm text-muted-foreground">No confirmed waits in this sample.</p>
          ) : null}
          {!detailed ? (
            <p className="text-sm text-muted-foreground">
              {focused !== undefined
                ? "Showing a bounded trace. Evidence lists all confirmed relationships, including those not drawn."
                : region
                  ? `Region exceeds the drawing limit. Select a ${taskTerm.one} or blockage in the index to draw its trace.`
                  : `${capitalise(workspaceTerm.one)} exceeds the drawing budget. Open a region or find any ${taskTerm.one} or blockage in the index.`}
            </p>
          ) : null}
          <AtlasMap
            plans={plans}
            nodes={index.nodes}
            waiting={waiting}
            meters={meters}
            focusKey={focusKey}
            traceKey={selected?.key}
            taskLabel={taskLabel}
            traceEdges={trace?.relationships ?? []}
            traced={traced}
            zoom={zoom}
            onFocus={setFocus}
            onSelect={select}
            onClear={clear}
            onRegion={setRegion}
          />
          {!region && unshown > 0 ? (
            <p className="text-sm text-muted-foreground">
              {unshown} more {unshown === 1 ? "region" : "regions"} · find their {taskTerm.many} or
              blockages in the index.
            </p>
          ) : null}
        </>
      ) : null}
      {index.cycles.length > 0 ? (
        <div className="border-t border-border py-2 text-sm">
          <p className="font-semibold text-warn">Dependency cycles · excluded from reach</p>
          <ul className="flex flex-wrap gap-x-2">
            {index.cycleByTask.size > 0
              ? [...index.cycleByTask.keys()].slice(0, 8).map((key) => {
                  const node = index.nodes.get(key);
                  return (
                    node && (
                      <li key={key}>
                        <Button onClick={() => select(node)} size="dense" variant="subtle">
                          {nodeTitle(node)}
                        </Button>
                      </li>
                    )
                  );
                })
              : null}
          </ul>
          {index.cycleByTask.size > 8 ? (
            <p className="text-xs text-muted-foreground">Find other cycle members in the index.</p>
          ) : null}
        </div>
      ) : null}
      {selected && trace ? (
        <AtlasEvidence
          id={evidenceId}
          index={index}
          node={selected}
          onSelect={select}
          trace={trace}
          readers={{
            workspace: props.project,
            snapshot,
            taskTerm,
            captured,
            stale,
            hrefOfTicket: props.hrefOfTicket,
            showTask: props.showTask,
          }}
        />
      ) : null}
    </div>
  );
}
