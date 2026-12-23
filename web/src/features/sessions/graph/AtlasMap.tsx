import type { LinkChecks } from "@overlord/api/client/types.gen";
import { cn } from "cn";
import { ArrowLeftIcon, ArrowRightIcon, HourglassIcon, SquareIcon } from "lucide-react";
import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { useWidth } from "@/lib/useWidth";
import { CiProgress } from "../CiProgress";
import type { AtlasNode, AtlasRegion, AtlasRelationship } from "./atlasIndex";
import {
  type AtlasGeometry,
  type AtlasLayout,
  type AtlasLayoutInput,
  createAtlasLayout,
} from "./atlasLayout";

export const SCENE_NODES = 80;
export const SCENE_EDGES = 120;

const DIRECTIONS: Readonly<Record<string, readonly [number, number]>> = {
  ArrowDown: [0, 1],
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
};

export const PHASE: Readonly<
  Record<Extract<AtlasNode, { kind: "blockage" }>["record"]["phase"], string>
> = {
  broken: "Watch failed",
  dispatching: "Delivering answer",
  mixed_evidence: "Mixed evidence",
  pending_answer: "Awaiting answer",
  pending_review: "Pending review",
  unarmed: "Not armed",
  waiting: "Waiting",
  watching: "Watching",
};

export type AtlasMeter = { readonly kind: "branch" | "main"; readonly checks: LinkChecks };

export function nodeTitle(node: AtlasNode): string {
  return node.kind === "task" ? node.record.safe_title : node.record.label;
}

const SHORT_LABELS: Record<Extract<AtlasNode, { kind: "blockage" }>["record"]["case"], string> = {
  catalog_pr_merged: "PR merged",
  datetime_reached: "Time reached",
  local_jobs_done: "Local jobs",
  node_online: "Node online",
  outside_pr_merged: "PR merged",
  overlord_live: "Upgrade",
  parked: "Manual hold",
  pr_checks_done: "PR checks",
  pr_merged: "PR merged",
  probe: "Probe",
  question: "Question",
  release_tag: "Release tag",
  run_done: "Run done",
  slack_reply: "Slack reply",
  task_dependency: "Dependency",
  ticket_closed: "Closure watch",
  timeout: "Timeout",
  trunk_checks_done: "Main checks",
  window_opened: "Window opens",
};

const PR_CASES: Partial<Record<Extract<AtlasNode, { kind: "blockage" }>["record"]["case"], true>> =
  {
    catalog_pr_merged: true,
    pr_checks_done: true,
    pr_merged: true,
    outside_pr_merged: true,
    trunk_checks_done: true,
  };

function footprint(node: AtlasNode | undefined, narrow: boolean) {
  if (node?.kind !== "blockage") return { height: 80, width: narrow ? 124 : 168 };
  // Reserve the CI lines for supported PR milestones even before an observation arrives; fresh checks never reflow the map.
  return PR_CASES[node.record.case]
    ? { height: 104, width: narrow ? 196 : 212 }
    : { height: 44, width: narrow ? 114 : 144 };
}

type RegionPlan = {
  readonly region: AtlasRegion;
  readonly label: string;
  readonly drawn: boolean;
  readonly canOpen: boolean;
};

type AtlasMapProps = {
  readonly plans: readonly RegionPlan[];
  readonly nodes: ReadonlyMap<string, AtlasNode>;
  readonly waiting: ReadonlySet<string>;
  readonly meters: ReadonlyMap<string, readonly AtlasMeter[]>;
  readonly focusKey: string | undefined;
  readonly traceKey: string | undefined;
  readonly taskLabel: string;
  readonly traceEdges: readonly AtlasRelationship[];
  readonly traced: ReadonlySet<string>;
  readonly zoom: number;
  readonly onFocus: (key: string) => void;
  readonly onSelect: (node: AtlasNode) => void;
  readonly onClear: () => void;
  readonly onRegion: (key: string) => void;
};

export function AtlasMap(props: AtlasMapProps) {
  const [canvas, setCanvas] = useState<HTMLFieldSetElement | null>(null);
  const narrow = (useWidth(canvas) ?? 640) < 560;
  const worker = useRef<AtlasLayout | null>(null);
  useEffect(
    () => () => {
      worker.current?.dispose();
      worker.current = null;
    },
    [],
  );
  const layout = (input: AtlasLayoutInput) => {
    worker.current ??= createAtlasLayout();
    return worker.current.layout(input);
  };
  const [ready, setReady] = useState<ReadonlyMap<string, readonly string[]>>(new Map());
  const first = props.plans.flatMap(({ region, drawn }) =>
    drawn ? (ready.get(region.key) ?? []) : [],
  );
  const tabKey =
    props.focusKey !== undefined && first.includes(props.focusKey) ? props.focusKey : first[0];
  const onKey = (event: KeyboardEvent) => {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (
      !(event.target instanceof HTMLButtonElement) ||
      !event.target.hasAttribute("data-atlas-node")
    )
      return;
    if (event.key === "Escape" && props.traceKey !== undefined) {
      event.preventDefault();
      event.stopPropagation();
      props.onClear();
      return;
    }
    const direction = DIRECTIONS[event.key];
    if (direction === undefined) return;
    event.preventDefault();
    const from = event.target.getBoundingClientRect();
    let next: HTMLButtonElement | undefined;
    let distance = Number.POSITIVE_INFINITY;
    for (const candidate of event.currentTarget.querySelectorAll<HTMLButtonElement>(
      "[data-atlas-node]",
    )) {
      const to = candidate.getBoundingClientRect();
      const x = to.x + to.width / 2 - (from.x + from.width / 2);
      const y = to.y + to.height / 2 - (from.y + from.height / 2);
      if (x * direction[0] + y * direction[1] <= 0) continue;
      const score = x * x + y * y;
      if (
        score < distance ||
        (score === distance &&
          (candidate.dataset.atlasNode ?? "") < (next?.dataset.atlasNode ?? ""))
      ) {
        next = candidate;
        distance = score;
      }
    }
    next?.focus();
  };
  return (
    <fieldset className="min-w-0" ref={setCanvas} aria-label="Dependency map" onKeyDown={onKey}>
      {props.plans.map(({ region, label, drawn, canOpen }) => (
        <section className="min-w-0 border-t border-border py-3" key={region.key}>
          <h3 className="flex items-baseline gap-2 text-sm font-semibold">
            {label}
            <span className="text-xs font-normal text-muted-foreground">
              {region.nodes.length} nodes
            </span>
          </h3>
          {drawn ? (
            <RegionDiagram
              {...props}
              layout={layout}
              narrow={narrow}
              region={region}
              label={label}
              tabKey={tabKey}
              onReady={(keys) => setReady((prev) => new Map(prev).set(region.key, keys))}
              viewportWidth={canvas?.clientWidth ?? 0}
            />
          ) : canOpen ? (
            <Button
              className="min-h-11"
              onClick={() => props.onRegion(region.key)}
              variant="subtle"
            >
              View region
            </Button>
          ) : null}
        </section>
      ))}
    </fieldset>
  );
}

type RegionDiagramProps = Pick<
  AtlasMapProps,
  | "nodes"
  | "waiting"
  | "meters"
  | "traceKey"
  | "taskLabel"
  | "traceEdges"
  | "traced"
  | "onFocus"
  | "onSelect"
  | "zoom"
> & {
  readonly layout: (input: AtlasLayoutInput) => Promise<AtlasGeometry>;
  readonly onReady: (keys: readonly string[]) => void;
  readonly label: string;
  readonly narrow: boolean;
  readonly region: AtlasRegion;
  readonly tabKey: string | undefined;
  readonly viewportWidth: number;
};

function RegionDiagram({
  layout,
  label,
  narrow,
  region,
  nodes,
  tabKey,
  onReady,
  viewportWidth,
  ...props
}: RegionDiagramProps) {
  // Only dimensions, keys and oriented pairs reach ELK. Updates to text, binding evidence or CI don't change the request.
  const request = JSON.stringify({
    direction: narrow ? "DOWN" : "RIGHT",
    nodes: region.nodes.map((key) => ({ key, ...footprint(nodes.get(key), narrow) })),
    edges: region.edges.map(({ prerequisite, waiter }) => ({ prerequisite, waiter })),
  } satisfies AtlasLayoutInput);
  const [reply, setReply] = useState<{ request: string; geometry: AtlasGeometry | null }>();
  const marker = useId();
  const scroll = useRef<HTMLDivElement>(null);
  const driver = useRef({ layout, onReady });
  useEffect(() => {
    driver.current = { layout, onReady };
  }, [layout, onReady]);
  useEffect(() => {
    let current = true;
    const accept = (geometry: AtlasGeometry | null) => {
      if (!current) return;
      setReply({ geometry, request });
      driver.current.onReady(geometry?.nodes.map(({ key }) => key) ?? []);
    };
    void driver.current
      .layout(JSON.parse(request) as AtlasLayoutInput)
      .then(accept, () => accept(null));
    return () => {
      current = false;
    };
  }, [request]);
  if (reply?.request !== request)
    return (
      <p className="p-3 text-xs text-muted-foreground" role="status">
        Laying out region…
      </p>
    );
  const geometry = reply.geometry;
  if (geometry === null)
    return (
      <p className="p-3 text-sm text-muted-foreground">
        Map layout unavailable. Use the index to read dependencies.
      </p>
    );
  return (
    <>
      {viewportWidth > 0 && geometry.width * props.zoom > viewportWidth ? (
        <fieldset className="flex justify-end gap-1" aria-label={`Pan ${label}`}>
          <Button
            size="dense"
            variant="quiet"
            onClick={() => scroll.current?.scrollBy({ left: -168 })}
          >
            <ArrowLeftIcon />
            Pan left
          </Button>
          <Button
            size="dense"
            variant="quiet"
            onClick={() => scroll.current?.scrollBy({ left: 168 })}
          >
            Pan right
            <ArrowRightIcon />
          </Button>
        </fieldset>
      ) : null}
      <div className="overflow-x-auto overscroll-x-contain" ref={scroll}>
        <div
          className="relative"
          style={{ height: geometry.height, width: geometry.width, zoom: props.zoom }}
        >
          <svg
            aria-hidden="true"
            className="pointer-events-none absolute inset-0"
            height={geometry.height}
            width={geometry.width}
          >
            <defs>
              {(["plain", "trace"] as const).map((tone) => (
                <marker
                  key={tone}
                  id={`${marker}-${tone}`}
                  markerWidth="7"
                  markerHeight="7"
                  refX="6"
                  refY="3.5"
                  orient="auto"
                  markerUnits="userSpaceOnUse"
                >
                  <path
                    d="M0 0 L7 3.5 L0 7Z"
                    className={tone === "trace" ? "fill-primary" : "fill-subtle-foreground"}
                  />
                </marker>
              ))}
            </defs>
            {geometry.edges.map(({ path, prerequisite, waiter }) => {
              const active = props.traceEdges.some(
                (edge) => edge.prerequisite === prerequisite && edge.waiter === waiter,
              );
              return (
                <path
                  className={active ? "stroke-primary" : "stroke-subtle-foreground"}
                  d={path}
                  fill="none"
                  key={`${prerequisite}:${waiter}`}
                  markerEnd={`url(#${marker}-${active ? "trace" : "plain"})`}
                  strokeWidth={active ? 2 : 1}
                />
              );
            })}
          </svg>
          {geometry.nodes.map(({ key, x, y, width, height }) => {
            const node = nodes.get(key);
            if (node === undefined) return null;
            const isTask = node.kind === "task";
            const picked = key === props.traceKey;
            const ring = props.traced.has(key) ? "border-primary" : "border-border-strong";
            const title = nodeTitle(node);
            const phase = isTask
              ? props.waiting.has(key)
                ? "Waiting"
                : "No wait shown"
              : PHASE[node.record.phase];
            const meters = props.meters.get(key);
            return (
              <div
                className="absolute flex items-center justify-start"
                key={key}
                style={{ top: y, left: x, width, height }}
              >
                <Button
                  aria-label={`${isTask ? props.taskLabel : "Blockage"}: ${title} · ${phase}`}
                  aria-pressed={picked}
                  className={cn(
                    "group/atlas-node flex text-left",
                    isTask
                      ? "size-full rounded-lg"
                      : "h-11 max-w-full min-w-11 items-center justify-center",
                    !isTask && (narrow ? "mx-auto self-end" : "ml-auto"),
                  )}
                  data-atlas-node={key}
                  onClick={() => props.onSelect(node)}
                  onFocus={() => props.onFocus(key)}
                  tabIndex={key === tabKey ? 0 : -1}
                  title={title}
                  variant="bare"
                >
                  {isTask ? (
                    <span
                      className={cn(
                        "flex size-full min-w-0 flex-col justify-center gap-0.5 rounded-lg border bg-card px-2.5 py-1 text-xs group-hover/atlas-node:bg-muted",
                        ring,
                        picked && "bg-accent",
                      )}
                    >
                      <span className="flex items-center gap-1.5 text-muted-foreground">
                        <SquareIcon aria-hidden="true" className="size-3" />
                        {node.record.display_id ?? props.taskLabel}
                      </span>
                      <span className="line-clamp-2 shrink-0 font-semibold leading-tight whitespace-normal text-foreground [overflow-wrap:anywhere]">
                        {title}
                      </span>
                      <span
                        className={props.waiting.has(key) ? "text-warn" : "text-muted-foreground"}
                      >
                        {phase}
                      </span>
                    </span>
                  ) : (
                    <span
                      className={cn(
                        "flex h-[22px] max-w-full items-center gap-1 rounded-full border bg-card px-2 text-xs text-foreground group-hover/atlas-node:bg-muted",
                        ring,
                        !narrow && "-mr-0.5",
                        narrow && "self-end",
                        picked && "bg-accent text-accent-foreground",
                      )}
                    >
                      <HourglassIcon aria-hidden="true" className="size-3 shrink-0" />
                      <span className="shrink-0 whitespace-nowrap">
                        {SHORT_LABELS[node.record.case]}
                      </span>
                    </span>
                  )}
                </Button>
                {meters && meters.length > 0 ? (
                  <div
                    className={cn(
                      "absolute flex max-w-full flex-col items-start gap-px rounded-sm bg-background",
                      narrow ? "top-2 left-2" : "right-0 bottom-0",
                    )}
                  >
                    {meters.map(({ kind, checks }) => (
                      <CiProgress checks={checks} compact key={kind} kind={kind} narrow />
                    ))}
                  </div>
                ) : null}
              </div>
            );
          })}
        </div>
      </div>
    </>
  );
}
