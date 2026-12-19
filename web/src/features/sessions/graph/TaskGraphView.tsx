import type { Vocab } from "@overlord/api/vocab";
import type { PulseClass } from "@overlord/core/sessions/attention";
import {
  chainOf,
  clustersOf,
  GRAPH_GROUPS,
  type GraphGroup,
  graphGroupOf,
  graphSignature,
  neighboursOf,
  type TaskGraph,
  type TaskGraphTask,
  withoutHubs,
} from "@overlord/core/sessions/taskGraph";
import {
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
  MOTION_SLOW_S,
} from "@overlord/core/tokens/motion";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { XIcon } from "lucide-react";
import { animate } from "motion";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ToggleGroup, ToggleGroupItem } from "@/components/atoms/ToggleGroup";
import { GraphCard } from "./GraphCard";
import { GraphLegend, NeedsLook } from "./GraphChrome";
import {
  ALPHA_DRAG,
  ALPHA_RECLUSTER,
  ALPHA_REFRESH,
  type Box,
  createLayout,
  fitView,
  hullPath,
  type LabelRequest,
  type Layout,
  placeCard,
  placeLabels,
  radiusOf,
  restingPoints,
  settle,
  toScreen,
  toWorld,
  type View,
  zoomAbout,
} from "./graphLayout";
import { EDGE_DASH, LOOK_FILL, LOOK_STROKE, lookOf, RING_STROKE } from "./graphLook";
import { clearPositions, readPositions, writePositions } from "./graphStore";

const GROUP_WORDS: Readonly<Record<GraphGroup, string>> = {
  files: "Shared files",
  project: "Project",
  repo: "Repository",
};
/** Pixel width of one character of a label, where the browser cannot measure SVG text (a test's jsdom). */
const CHAR_PX = 7.2;

/** The drawn width of `el` showing `text`: measured once per text and font, cached. */
function textWidth(el: SVGTextElement, text: string, cache: Map<string, number>): number {
  const key = `${el.getAttribute("class") ?? ""}\n${text}`;
  const known = cache.get(key);
  if (known !== undefined) {
    return known;
  }
  if (el.textContent !== text) {
    el.textContent = text;
  }
  const measured = typeof el.getComputedTextLength === "function" ? el.getComputedTextLength() : 0;
  const width = measured > 0 ? measured : text.length * CHAR_PX;
  cache.set(key, width);
  return width;
}
const LABEL_MAX = 24;
const LABEL_MAX_PHONE = 20;

type Size = { readonly width: number; readonly height: number };
/** The SVG elements the simulation tick moves, by node, edge and hull id: React draws them once, the tick sets their geometry. */
type Registry = {
  nodes: Map<string, SVGGElement>;
  edgePaths: Map<string, SVGPathElement>;
  edgeHeads: Map<string, SVGPathElement>;
  hullPaths: Map<string, SVGPathElement>;
  hullTexts: Map<string, SVGTextElement>;
  labels: Map<string, SVGTextElement>;
};

/** A ref callback that files its element in `map` under `key`, and forgets it on unmount. */
function filed<T extends Element>(map: Map<string, T>, key: string) {
  return (el: T | null) => {
    if (el === null) {
      map.delete(key);
    } else {
      map.set(key, el);
    }
  };
}

function shortTitle(title: string, max: number): string {
  return title.length > max ? `${title.slice(0, max - 1)}…` : title;
}

/**
 * The Tasks page's Graph view: every open task a dot in a live force simulation, edges per relation, soft hulls around
 * the Group by key. Hover lights a dot's neighbours and floats a card; click pins the task (the dock's Ticket tab) and
 * keeps its whole chain lit; a pulse count lights its class. SVG nodes are moved by the simulation tick through refs,
 * not by React; Motion carries the fades. On a phone the simulation lays one scrolling column.
 */
export function TaskGraphView({
  graph: full,
  vocab,
  workspace,
  group,
  onGroup,
  pinned,
  onPin,
  lit,
  onLit,
  phone,
  reduced,
}: {
  readonly graph: TaskGraph;
  readonly vocab: Vocab;
  /** The workspace key positions are remembered under. */
  readonly workspace: string;
  readonly group: GraphGroup;
  readonly onGroup: (group: GraphGroup) => void;
  /** The pinned task's slug (the dock's open Ticket tab), or null. */
  readonly pinned: string | null;
  readonly onPin: (slug: string | null) => void;
  /** The pulse class lit, or null. */
  readonly lit: PulseClass | null;
  readonly onLit: (c: PulseClass | null) => void;
  readonly phone: boolean;
  readonly reduced: boolean;
}) {
  // A phone draws no hubs: the task's sheet says what it waits on.
  const graph = useMemo(() => (phone ? withoutHubs(full) : full), [full, phone]);
  const shell = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState<Size | null>(null);
  const [hover, setHover] = useState<string | null>(null);
  const [cardAt, setCardAt] = useState<{ x: number; y: number } | null>(null);
  const [epoch, setEpoch] = useState(0);
  const [litIndex, setLitIndex] = useState(0);
  const card = useRef<HTMLDivElement>(null);
  const world = useRef<SVGGElement>(null);
  const hullLayer = useRef<SVGGElement>(null);
  const svg = useRef<SVGSVGElement>(null);
  const layoutRef = useRef<Layout | null>(null);
  const viewRef = useRef<View>({ k: 1, x: 0, y: 0 });
  const reg = useRef<Registry>({
    edgeHeads: new Map(),
    edgePaths: new Map(),
    hullPaths: new Map(),
    hullTexts: new Map(),
    labels: new Map(),
    nodes: new Map(),
  });
  const frame = useRef(0);
  const drag = useRef<{ id: string; moved: boolean; sx: number; sy: number } | null>(null);
  const pan = useRef<{ x: number; y: number } | null>(null);
  const pointers = useRef(new Map<number, { x: number; y: number }>());
  const pinch = useRef<number | null>(null);
  const lastGroup = useRef(group);
  const lastSize = useRef<Size | null>(null);
  const widths = useRef(new Map<string, number>());

  const clusters = useMemo(() => clustersOf(graph, group), [graph, group]);
  const signature = graphSignature(graph, clusters);
  const tasks = useMemo(
    () => graph.nodes.filter((n): n is TaskGraphTask => n.kind === "task"),
    [graph],
  );
  const needsLook = useMemo(
    () =>
      tasks
        .filter((t) => t.attention !== undefined)
        .toSorted(
          (a, b) =>
            (a.attention === "destructive" ? 0 : a.attention === "warn" ? 1 : 2) -
            (b.attention === "destructive" ? 0 : b.attention === "warn" ? 1 : 2),
        ),
    [tasks],
  );
  const litIds = useMemo(
    () => (lit === null ? [] : tasks.filter((t) => t.pulse.includes(lit)).map((t) => t.id)),
    [lit, tasks],
  );
  const litSet = useMemo<Set<string> | null>(() => {
    if (lit !== null) {
      return new Set(litIds);
    }
    if (hover === null && pinned === null) {
      return null;
    }
    const set =
      pinned === null || !graph.byId.has(pinned) ? new Set<string>() : chainOf(graph, pinned);
    if (hover !== null) {
      for (const id of neighboursOf(graph, hover)) {
        set.add(id);
      }
    }
    return set.size === 0 ? null : set;
  }, [lit, litIds, hover, pinned, graph]);

  // The canvas's size, kept live.
  useLayoutEffect(() => {
    const el = canvas.current;
    if (el === null) {
      return;
    }
    const measure = () => {
      const r = el.getBoundingClientRect();
      setSize((prev) =>
        prev !== null && prev.width === r.width && prev.height === r.height
          ? prev
          : { height: r.height, width: r.width },
      );
    };
    measure();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const applyView = useCallback(() => {
    const v = viewRef.current;
    world.current?.setAttribute("transform", `translate(${v.x} ${v.y}) scale(${v.k})`);
  }, []);

  /** Draws the layout's current positions into the registered elements: dots, edges, hulls, labels, the card. */
  const paint = () => {
    const layout = layoutRef.current;
    const r = reg.current;
    if (layout === null || size === null) {
      return;
    }
    const v = viewRef.current;
    const byId = new Map(layout.nodes.map((n) => [n.id, n]));
    for (const [id, el] of r.nodes) {
      const n = byId.get(id);
      if (n !== undefined) {
        el.setAttribute("transform", `translate(${n.x.toFixed(1)} ${n.y.toFixed(1)})`);
      }
    }
    for (const l of layout.links) {
      const path = r.edgePaths.get(l.edge.id);
      const head = r.edgeHeads.get(l.edge.id);
      if (path === undefined || head === undefined) {
        continue;
      }
      const s = l.source as { x: number; y: number; r: number };
      const z = l.target as { x: number; y: number; r: number };
      const dx = z.x - s.x;
      const dy = z.y - s.y;
      const d = Math.hypot(dx, dy) || 1;
      const ux = dx / d;
      const uy = dy / d;
      const x0 = s.x + ux * (s.r + 2);
      const y0 = s.y + uy * (s.r + 2);
      const x1 = z.x - ux * (z.r + 3);
      const y1 = z.y - uy * (z.r + 3);
      path.setAttribute(
        "d",
        `M${x0.toFixed(1)} ${y0.toFixed(1)} L${x1.toFixed(1)} ${y1.toFixed(1)}`,
      );
      const bx = x1 - ux * 6;
      const by = y1 - uy * 6;
      head.setAttribute(
        "d",
        `M${x1.toFixed(1)} ${y1.toFixed(1)} L${(bx - uy * 3.5).toFixed(1)} ${(by + ux * 3.5).toFixed(1)} L${(bx + uy * 3.5).toFixed(1)} ${(by - ux * 3.5).toFixed(1)} Z`,
      );
    }
    // Hulls: the path in world units, its header in screen pixels, kept inside the canvas.
    const headers: Box[] = [];
    for (const c of clusters.clusters) {
      const hullEl = r.hullPaths.get(c.key);
      const text = r.hullTexts.get(c.key);
      const ms = c.members.map((id) => byId.get(id)).filter((n) => n !== undefined);
      if (hullEl === undefined || text === undefined || ms.length === 0) {
        continue;
      }
      hullEl.setAttribute("d", hullPath(ms, 2));
      const left = Math.min(...ms.map((n) => (n.x - n.r) * v.k + v.x)) - 8;
      // Above the hull's soft edge: its padding (2) and half its stroke (18), in world units, then 6px.
      const top = Math.min(...ms.map((n) => (n.y - n.r - 20) * v.k + v.y)) - 6;
      const width = textWidth(text, text.textContent ?? "", widths.current);
      const x = Math.max(8, Math.min(size.width - width - 8, left));
      // A header never sits on an earlier one (the loudest cluster's is placed first): it steps up a line.
      let y = Math.max(16, top);
      while (
        headers.some((b) => x < b.x + b.w && b.x < x + width && y - 13 < b.y + b.h && b.y < y + 3)
      ) {
        y -= 16;
      }
      text.setAttribute("x", x.toFixed(1));
      text.setAttribute("y", y.toFixed(1));
      headers.push({ h: 16, w: width + 4, x: x - 2, y: y - 13 });
    }
    // Labels, by priority, in screen pixels so they keep their size at any zoom.
    const max = phone ? LABEL_MAX_PHONE : LABEL_MAX;
    const base = v.k >= 1 ? 1 : v.k <= 0.55 ? 0 : (v.k - 0.55) / 0.45;
    const requests: LabelRequest[] = [];
    const texts = new Map<string, string>();
    for (const n of layout.nodes) {
      const node = n.node;
      const full = hover === n.id || pinned === n.id;
      const loud = node.kind === "task" && node.attention !== undefined;
      const holdsMany = node.kind !== "ghost" && node.holds >= 2;
      const isLit = litSet?.has(n.id) === true;
      const show =
        litSet !== null ? isLit : loud || holdsMany || (tasks.length > 30 ? false : base > 0);
      if (!show) {
        continue;
      }
      const raw = node.title;
      const text = full ? raw : shortTitle(raw, max) + (node.kind === "ghost" ? " · closed" : "");
      texts.set(n.id, text);
      const p = toScreen(v, n);
      const labelEl = r.labels.get(n.id);
      requests.push({
        always: loud || full,
        id: n.id,
        priority: full ? 0 : isLit ? 1 : loud ? 2 : holdsMany ? 3 : node.kind === "hub" ? 4 : 5,
        r: n.r * v.k,
        width:
          labelEl === undefined ? text.length * CHAR_PX : textWidth(labelEl, text, widths.current),
        x: p.x,
        y: p.y,
      });
    }
    const dots = layout.nodes.map((n) => {
      const p = toScreen(v, n);
      return { id: n.id, r: n.r * v.k, x: p.x, y: p.y };
    });
    const slots = placeLabels({
      dots,
      k: 1,
      obstacles: headers,
      requests,
      view: { x0: 0, x1: size.width, y0: 0 },
    });
    // The labels of what is lit, which the card must not cover either.
    const litLabels: Box[] = [];
    for (const [id, el] of r.labels) {
      const slot = slots.get(id);
      const text = texts.get(id);
      if (slot === undefined || text === undefined) {
        el.style.opacity = "0";
        continue;
      }
      el.textContent = text;
      el.setAttribute("x", slot.x.toFixed(1));
      el.setAttribute("y", slot.y.toFixed(1));
      el.setAttribute("text-anchor", slot.anchor);
      el.style.opacity = "1";
      if (litSet?.has(id) === true && id !== hover) {
        const w = requests.find((q) => q.id === id)?.width ?? 0;
        const x0 =
          slot.anchor === "start" ? slot.x : slot.anchor === "end" ? slot.x - w : slot.x - w / 2;
        litLabels.push({ h: 20, w: w + 6, x: x0 - 3, y: slot.y - 14 });
      }
    }
    // The card: clear of the pinned dot, every lit neighbour and the hull headers.
    if (hover !== null) {
      const n = byId.get(hover);
      if (n === undefined || n.node.kind !== "task") {
        setCardAt(null);
        return;
      }
      const at = toScreen(v, n);
      const keep: Box[] = [...litLabels];
      const nearby = new Set<string>(neighboursOf(graph, hover));
      if (pinned !== null) {
        nearby.add(pinned);
      }
      let sum = { x: 0, y: 0, n: 0 };
      for (const id of nearby) {
        const m = byId.get(id);
        if (m === undefined || id === hover) {
          continue;
        }
        const p = toScreen(v, m);
        keep.push({
          h: 2 * (m.r * v.k + 6),
          w: 2 * (m.r * v.k + 6),
          x: p.x - m.r * v.k - 6,
          y: p.y - m.r * v.k - 6,
        });
        sum = { n: sum.n + 1, x: sum.x + p.x, y: sum.y + p.y };
      }
      const el = card.current;
      const next = placeCard({
        awayFrom: sum.n === 0 ? null : { x: sum.x / sum.n, y: sum.y / sum.n },
        bounds: { h: size.height, w: size.width },
        card: { h: el?.offsetHeight || 150, w: el?.offsetWidth || 256 },
        dot: { r: n.r * v.k, x: at.x, y: at.y },
        avoid: headers,
        keepClear: keep,
      });
      setCardAt((prev) => (prev !== null && prev.x === next.x && prev.y === next.y ? prev : next));
    }
  };
  const paintRef = useRef(paint);
  paintRef.current = paint;

  /** Steps the simulation each frame until it rests; a rest saves the positions. */
  const run = () => {
    cancelAnimationFrame(frame.current);
    const layout = layoutRef.current;
    if (layout === null) {
      return;
    }
    const step = () => {
      layout.sim.tick();
      paintRef.current();
      if (layout.sim.alpha() > layout.sim.alphaMin() || layout.sim.alphaTarget() > 0) {
        frame.current = requestAnimationFrame(step);
      } else {
        writePositions(workspace, layout.nodes);
      }
    };
    frame.current = requestAnimationFrame(step);
  };

  // Build the simulation when the graph's shape, its grouping, the canvas or a reset changes; a refresh that
  // changes none of them keeps it, and only its data moves.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `signature` stands for graph and clusters; reading them here is by design.
  useEffect(() => {
    if (size === null) {
      return;
    }
    const prev = layoutRef.current;
    const positions = new Map(readPositions(workspace));
    for (const n of prev?.nodes ?? []) {
      positions.set(n.id, { x: n.x, y: n.y });
    }
    const layout = createLayout(graph, clusters, { ...size, phone, positions });
    layoutRef.current = layout;
    const warm = layout.nodes.some((n) => positions.has(n.id));
    const regrouped = lastGroup.current !== group;
    lastGroup.current = group;
    // The camera fits where the graph will rest, so it never chases it.
    layout.sim.alpha(warm ? (regrouped ? ALPHA_RECLUSTER : ALPHA_REFRESH) : 1);
    const rest = restingPoints(layout);
    const fitted = fitView(
      layout.nodes.map((n, i) => ({ r: n.r, x: rest[i]?.x ?? n.x, y: rest[i]?.y ?? n.y })),
      size,
      phone,
    );
    // The camera keeps the reader's pan and zoom across a refresh; a first draw, a regroup, a resize or a reset refits.
    if (prev === null || regrouped || lastSize.current !== size) {
      viewRef.current = fitted;
    }
    lastSize.current = size;
    applyView();
    if (phone && svg.current !== null) {
      const ys = rest.map((p) => p.y);
      svg.current.setAttribute(
        "height",
        String(Math.max(size.height, (Math.max(...ys) - Math.min(...ys)) * fitted.k + 140)),
      );
    }
    if (reduced) {
      // The simulation runs to rest unseen and the settled graph fades in; nothing drifts.
      settle(layout);
      paintRef.current();
      writePositions(workspace, layout.nodes);
      if (svg.current !== null) {
        animate(
          svg.current,
          { opacity: [0, 1] },
          { duration: MOTION_DURATION_S, ease: MOTION_EASE },
        );
      }
    } else {
      paintRef.current();
      run();
      if (hullLayer.current !== null) {
        animate(
          hullLayer.current,
          { opacity: [0, 1] },
          { delay: MOTION_FAST_S, duration: MOTION_SLOW_S, ease: MOTION_EASE_MOVE },
        );
      }
    }
    return () => cancelAnimationFrame(frame.current);
  }, [signature, size, phone, reduced, epoch, applyView]);

  // A refresh that kept the layout: the nodes carry the fresh facts, and the picture repaints.
  // It runs after every render: a hover, a pin or a lit class changes what the picture shows, not where it sits.
  useEffect(() => {
    const layout = layoutRef.current;
    if (layout === null) {
      return;
    }
    for (const n of layout.nodes) {
      n.node = graph.byId.get(n.id) ?? n.node;
    }
    paintRef.current();
  });

  // Pinning scrolls a phone's dot into the strip above the sheet.
  useEffect(() => {
    const layout = layoutRef.current;
    const n = pinned === null ? undefined : layout?.nodes.find((m) => m.id === pinned);
    if (phone && n !== undefined && canvas.current !== null) {
      canvas.current.scrollTop = Math.max(0, n.y * viewRef.current.k + viewRef.current.y - 120);
    }
  }, [pinned, phone]);

  // Lighting a class fits the view to it.
  useEffect(() => {
    const layout = layoutRef.current;
    if (lit === null || layout === null || size === null || phone) {
      return;
    }
    const members = layout.nodes.filter((n) => litIds.includes(n.id));
    if (members.length > 0) {
      viewRef.current = fitView(members, size, false);
      applyView();
      paintRef.current();
    }
    setLitIndex(0);
  }, [lit, litIds, size, phone, applyView]);

  const focusOn = (id: string) => {
    const layout = layoutRef.current;
    const n = layout?.nodes.find((m) => m.id === id);
    if (n === undefined || size === null) {
      return;
    }
    const v = viewRef.current;
    viewRef.current = { k: v.k, x: size.width / 2 - n.x * v.k, y: size.height / 2 - n.y * v.k };
    applyView();
    paintRef.current();
  };

  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        setHover(null);
        setCardAt(null);
        onPin(null);
        onLit(null);
      } else if (
        lit !== null &&
        litIds.length > 0 &&
        (ev.key === "ArrowRight" || ev.key === "ArrowLeft")
      ) {
        const next =
          (litIndex + (ev.key === "ArrowRight" ? 1 : -1) + litIds.length) % litIds.length;
        setLitIndex(next);
        const id = litIds[next];
        if (id !== undefined) {
          focusOn(id);
        }
      }
    };
    const el = shell.current;
    el?.addEventListener("keydown", onKey);
    return () => el?.removeEventListener("keydown", onKey);
  });

  const local = (ev: { clientX: number; clientY: number }) => {
    const r = svg.current?.getBoundingClientRect();
    return { x: ev.clientX - (r?.left ?? 0), y: ev.clientY - (r?.top ?? 0) };
  };
  const slugOf = (target: EventTarget | null): string | null =>
    target instanceof Element
      ? (target.closest<SVGElement>("[data-node]")?.dataset.node ?? null)
      : null;

  const onPointerDown = (ev: React.PointerEvent<SVGSVGElement>) => {
    pointers.current.set(ev.pointerId, local(ev));
    if (pointers.current.size === 2) {
      const [a, b] = [...pointers.current.values()];
      pinch.current = a !== undefined && b !== undefined ? Math.hypot(a.x - b.x, a.y - b.y) : null;
      drag.current = null;
      pan.current = null;
      return;
    }
    const id = slugOf(ev.target);
    const p = local(ev);
    if (id !== null) {
      drag.current = { id, moved: false, sx: ev.clientX, sy: ev.clientY };
    } else if (!phone) {
      pan.current = { x: p.x - viewRef.current.x, y: p.y - viewRef.current.y };
    }
    ev.currentTarget.setPointerCapture(ev.pointerId);
  };
  const onPointerMove = (ev: React.PointerEvent<SVGSVGElement>) => {
    const layout = layoutRef.current;
    const p = local(ev);
    if (pointers.current.has(ev.pointerId)) {
      pointers.current.set(ev.pointerId, p);
    }
    if (pinch.current !== null && pointers.current.size === 2) {
      const [a, b] = [...pointers.current.values()];
      if (a !== undefined && b !== undefined) {
        const d = Math.hypot(a.x - b.x, a.y - b.y);
        viewRef.current = zoomAbout(viewRef.current, d / (pinch.current || d), {
          x: (a.x + b.x) / 2,
          y: (a.y + b.y) / 2,
        });
        pinch.current = d;
        applyView();
        paintRef.current();
      }
      return;
    }
    const d = drag.current;
    if (d !== null && layout !== null && !phone) {
      if (!d.moved && Math.hypot(ev.clientX - d.sx, ev.clientY - d.sy) > 3) {
        d.moved = true;
        setHover(null);
        setCardAt(null);
        if (!reduced) {
          layout.sim.alphaTarget(ALPHA_DRAG);
          run();
        }
      }
      const n = layout.nodes.find((m) => m.id === d.id);
      if (d.moved && n !== undefined) {
        const w = toWorld(viewRef.current, p);
        n.fx = w.x;
        n.fy = w.y;
        if (reduced) {
          n.x = w.x;
          n.y = w.y;
          paintRef.current();
        }
      }
    } else if (pan.current !== null) {
      viewRef.current = { k: viewRef.current.k, x: p.x - pan.current.x, y: p.y - pan.current.y };
      applyView();
      paintRef.current();
    }
  };
  const onPointerUp = (ev: React.PointerEvent<SVGSVGElement>) => {
    pointers.current.delete(ev.pointerId);
    pinch.current = null;
    const layout = layoutRef.current;
    const d = drag.current;
    drag.current = null;
    pan.current = null;
    if (d === null || layout === null) {
      return;
    }
    const n = layout.nodes.find((m) => m.id === d.id);
    if (!d.moved) {
      if (n?.node.kind === "task") {
        onPin(d.id);
      }
      return;
    }
    if (n !== undefined) {
      n.fx = null;
      n.fy = null;
    }
    layout.sim.alphaTarget(0);
    if (reduced) {
      // A drag jumps: the rest is computed unseen.
      layout.sim.alpha(ALPHA_REFRESH);
      settle(layout, 60);
      paintRef.current();
      writePositions(workspace, layout.nodes);
    }
  };
  const onWheel = (ev: React.WheelEvent<SVGSVGElement>) => {
    if (phone) {
      return;
    }
    viewRef.current = zoomAbout(viewRef.current, Math.exp(-ev.deltaY * 0.0015), local(ev));
    applyView();
    paintRef.current();
  };
  const zoomBy = (factor: number) => {
    if (size === null) {
      return;
    }
    viewRef.current = zoomAbout(viewRef.current, factor, { x: size.width / 2, y: size.height / 2 });
    applyView();
    paintRef.current();
  };
  const fit = () => {
    const layout = layoutRef.current;
    if (layout !== null && size !== null) {
      viewRef.current = fitView(layout.nodes, size, phone);
      applyView();
      paintRef.current();
    }
  };
  const reset = () => {
    clearPositions(workspace);
    layoutRef.current = null;
    setEpoch((e) => e + 1);
  };

  // wheel must be non-passive to stop the page scrolling under the graph.
  useEffect(() => {
    const el = svg.current;
    const stop = (ev: WheelEvent) => ev.preventDefault();
    if (phone) {
      return;
    }
    el?.addEventListener("wheel", stop, { passive: false });
    return () => el?.removeEventListener("wheel", stop);
  }, [phone]);

  /** What makes a task's dot a control: focusable, a button, hover and focus show its card, Enter pins it. */
  const taskProps = (n: TaskGraphTask) => ({
    "aria-label": n.title,
    onBlur: () => setHover(null),
    onFocus: () => setHover(n.id),
    onKeyDown: (ev: React.KeyboardEvent) => {
      if (ev.key === "Enter") {
        onPin(n.id);
      }
    },
    onPointerEnter: () => !drag.current && setHover(n.id),
    onPointerLeave: () => !drag.current?.moved && setHover(null),
    role: "button",
    style: { cursor: "pointer" },
    tabIndex: 0,
  });

  const groups = GRAPH_GROUPS.filter((g) => g !== "project" || graph.hasProjects);
  const hoverTask = hover === null ? null : graph.byId.get(hover);
  const empty = tasks.length === 0;
  return (
    <div className="flex min-w-0 flex-col gap-3" data-slot="task-graph" ref={shell}>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <span className="text-xs text-muted-foreground" id="graph-group-label">
          Group by
        </span>
        <ToggleGroup
          aria-labelledby="graph-group-label"
          onValueChange={(next) => {
            const g = graphGroupOf(next[0]);
            if (g !== null) {
              onGroup(g);
            }
          }}
          size="sm"
          spacing={1}
          value={[group]}
          variant="button"
        >
          {groups.map((g) => (
            <ToggleGroupItem
              className="pointer-coarse:h-11 pointer-coarse:min-w-11"
              key={g}
              value={g}
            >
              {GROUP_WORDS[g]}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        {pinned === null ? null : (
          <Button onClick={() => onPin(null)} size="xs" variant="outline">
            Unpin {graph.byId.get(pinned)?.title ?? pinned}
            <XIcon />
          </Button>
        )}
      </div>
      <GraphLegend phone={phone} vocab={vocab} />
      <NeedsLook graph={graph} onPick={onPin} phone={phone} tasks={needsLook} vocab={vocab} />
      <div
        className={cn(
          "relative min-h-[26rem] overflow-hidden rounded-md border bg-background",
          phone ? "h-[60dvh] overflow-y-auto" : "h-[max(28rem,62dvh)]",
        )}
        data-slot="task-graph-canvas"
        ref={canvas}
      >
        {empty ? (
          <p className="p-4 text-sm text-muted-foreground">Nothing open to draw.</p>
        ) : (
          <svg
            aria-label={`Graph of ${tasks.length} open ${word(vocab, "ticket", { count: tasks.length })}`}
            className={cn("block touch-none select-none", phone ? "w-full" : "size-full")}
            height={size?.height ?? 0}
            onPointerCancel={onPointerUp}
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onWheel={onWheel}
            ref={svg}
            width={size?.width ?? 0}
          >
            <g ref={world}>
              <g ref={hullLayer}>
                {clusters.clusters.map((c) => (
                  <path
                    className={
                      litSet !== null && !c.members.some((id) => litSet.has(id)) ? "opacity-40" : ""
                    }
                    key={c.key}
                    ref={filed(reg.current.hullPaths, c.key)}
                    // A soft hull: the card surface, its round stroke as wide as the padding.
                    style={{
                      fill: "var(--card)",
                      stroke: "var(--card)",
                      strokeLinejoin: "round",
                      strokeWidth: 36,
                    }}
                  />
                ))}
              </g>
              <g>
                {graph.edges.map((e) => {
                  const hot = litSet === null ? false : litSet.has(e.from) && litSet.has(e.to);
                  const dim = litSet !== null && !hot;
                  const quiet = e.kind === "blocked" && tasks.length > 30 && !hot;
                  return (
                    <g display={quiet ? "none" : undefined} key={e.id}>
                      <path
                        fill="none"
                        ref={filed(reg.current.edgePaths, e.id)}
                        stroke={hot ? "var(--primary)" : "var(--subtle-foreground)"}
                        strokeDasharray={EDGE_DASH[e.kind]}
                        strokeLinecap={e.kind === "continues" ? "round" : "butt"}
                        strokeOpacity={dim ? 0.25 : 1}
                        strokeWidth={hot ? 2 : 1.25}
                      />
                      <path
                        fill={hot ? "var(--primary)" : "var(--subtle-foreground)"}
                        fillOpacity={dim ? 0.25 : 1}
                        ref={filed(reg.current.edgeHeads, e.id)}
                      />
                    </g>
                  );
                })}
              </g>
              <g>
                {graph.nodes.map((n) => {
                  const dim = litSet !== null && !litSet.has(n.id);
                  const look = n.kind === "task" ? lookOf(n.status) : "muted";
                  const r = radiusOf(n);
                  const ring = n.kind === "task" && n.attention !== undefined ? n.attention : null;
                  return (
                    <g
                      className="outline-none [&:focus-visible>.focus]:opacity-100"
                      data-node={n.id}
                      key={n.id}
                      ref={filed(reg.current.nodes, n.id)}
                      {...(n.kind === "task" ? taskProps(n) : {})}
                    >
                      <circle
                        className="focus opacity-0"
                        fill="none"
                        r={r + 6}
                        stroke="var(--ring)"
                        strokeWidth={2}
                      />
                      {pinned === n.id ? (
                        <circle fill="none" r={r + 5} stroke="var(--primary)" strokeWidth={2} />
                      ) : null}
                      {n.kind === "hub" ? (
                        <rect
                          fill="var(--card)"
                          height={r * 2}
                          rx={2}
                          stroke={dim ? "var(--border-strong)" : "var(--muted-foreground)"}
                          strokeWidth={1.5}
                          width={r * 2}
                          x={-r}
                          y={-r}
                        />
                      ) : n.kind === "ghost" ? (
                        <circle
                          fill="none"
                          r={r}
                          stroke="var(--muted-foreground)"
                          strokeDasharray="2 2"
                          strokeWidth={1.5}
                        />
                      ) : (
                        <circle
                          r={r}
                          style={{
                            fill: dim ? "var(--muted)" : LOOK_FILL[look],
                            stroke: dim ? "var(--border-strong)" : LOOK_STROKE[look],
                            strokeWidth: 1.5,
                          }}
                        />
                      )}
                      {ring === null ? null : (
                        <circle
                          fill="none"
                          r={r + 3}
                          stroke={RING_STROKE[ring]}
                          strokeDasharray={ring === "info" ? "3 2" : undefined}
                          strokeWidth={1.5}
                        />
                      )}
                    </g>
                  );
                })}
              </g>
            </g>
            <g className="pointer-events-none">
              {clusters.clusters.map((c) => (
                <text
                  className="fill-foreground text-2xs font-medium uppercase"
                  key={c.key}
                  ref={filed(reg.current.hullTexts, c.key)}
                >
                  {c.label} {c.members.length}
                  {c.loud > 0 && c.worst !== undefined ? (
                    <tspan style={{ fill: RING_STROKE[c.worst] }}>
                      {` · ${c.loud} need${c.loud === 1 ? "s" : ""} a look`}
                    </tspan>
                  ) : null}
                </text>
              ))}
              {graph.nodes.map((n) => (
                <text
                  className={cn(
                    "text-2xs font-medium",
                    litSet !== null && !litSet.has(n.id)
                      ? "fill-muted-foreground"
                      : "fill-foreground",
                  )}
                  key={n.id}
                  ref={filed(reg.current.labels, n.id)}
                  style={{
                    opacity: 0,
                    paintOrder: "stroke",
                    stroke: "var(--background)",
                    strokeLinejoin: "round",
                    strokeWidth: 3,
                  }}
                />
              ))}
            </g>
          </svg>
        )}
        {hoverTask?.kind === "task" && cardAt !== null ? (
          <GraphCard at={cardAt} cardRef={card} graph={graph} task={hoverTask} vocab={vocab} />
        ) : null}
        {phone ? null : (
          <div className="absolute right-2 bottom-2 flex gap-1 rounded-md border bg-card p-1">
            <Button aria-label="Zoom out" onClick={() => zoomBy(1 / 1.3)} size="xs" variant="ghost">
              −
            </Button>
            <Button onClick={fit} size="xs" variant="ghost">
              Fit
            </Button>
            <Button aria-label="Zoom in" onClick={() => zoomBy(1.3)} size="xs" variant="ghost">
              +
            </Button>
            <Button onClick={reset} size="xs" variant="ghost">
              Reset
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
