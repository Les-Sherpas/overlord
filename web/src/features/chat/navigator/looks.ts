/**
 * The minimap's two looks, each a way to draw the same marks on its canvas. Kept apart from the component so the
 * canvas code reads as drawing only: where a mark sits and how tall comes from the log, what it looks like from here.
 *
 * What VS Code's minimap teaches, and every look here follows:
 * - the body is a texture, not a chart: neutral ink at low alpha, drawn at one fixed ratio, so its shape (long and
 *   short lines, gaps, paragraphs) is what the eye recognises; colour is the exception, never the ground;
 * - colour sits where VS Code puts it: a translucent wash across the row it marks; the lane at the right carries each
 *   moment's shape (`MARK_GLYPH`), so its kind is never told by colour alone;
 * - lines and gaps land on whole device pixels, so nothing shimmers into grey mush at 1x or 2x;
 * - the viewport is a flat translucent fill with no border (see `Minimap`), lighter than any mark.
 */

import type { NavKind, NavMark } from "@overlord/core/chat/navigator/entries";
import type { Box } from "@overlord/core/chat/navigator/layout";
import type { MinimapLook } from "@overlord/core/reading/reading";
import { MARK_GLYPH } from "./kinds";

/** What each look is called, and what it is, for the stories. */
export const LOOK_LABELS: Record<MinimapLook, { readonly name: string; readonly about: string }> = {
  blocks: {
    about:
      "Soft blocks with a gap, one per row: yours on the right, moments tinted in their colour.",
    name: "Blocks",
  },
  code: {
    about:
      "VS Code's texture: lines of words, a wash on the rows that matter and their shape at the right.",
    name: "Code",
  },
};

/** The colours a look draws in, read off the page's tokens. */
export type Palette = {
  readonly kinds: Record<NavKind, string>;
  /** Neutral ink for the body: `--muted-foreground`, drawn at low alpha. */
  readonly ink: string;
};

type Scene = {
  readonly context: CanvasRenderingContext2D;
  readonly width: number;
  readonly column: number;
  readonly scale: number;
  /** Map pixels from the column's top to the log's top: negative once the map has scrolled. */
  readonly offset: number;
  /** Device pixels per CSS pixel: marks are snapped to this grid. */
  readonly ratio: number;
  /** The marks in the order they are drawn: a problem or an ask last, never hidden under an update. */
  readonly marks: readonly NavMark[];
  readonly boxes: ReadonlyMap<string, Box>;
  readonly palette: Palette;
};

const isUser = (kind: NavKind) => kind === "user" || kind === "question";

/** FNV-1a's 32-bit offset basis and prime: `noise` hashes the row key with it. */
const FNV_OFFSET = 2166136261;
const FNV_PRIME = 16777619;
/** A final avalanche multiplier, so neighbouring `i` give unrelated values. */
const MIX = 1274126177;
/** 2^32: an unsigned 32-bit hash divided by it lands in [0, 1). */
const UINT32_RANGE = 4294967296;

/** A number in [0, 1) for line `i` of the row `key`: the same row draws the same lines on every redraw. */
function noise(key: string, i: number): number {
  let h = FNV_OFFSET ^ i;
  for (let c = 0; c < key.length; c++) {
    h = Math.imul(h ^ key.charCodeAt(c), FNV_PRIME);
  }
  h = Math.imul(h ^ (h >>> 13), MIX);
  return ((h ^ (h >>> 16)) >>> 0) / UINT32_RANGE;
}

/** A place on the canvas, in CSS pixels. */
type Area = { readonly x: number; readonly y: number; readonly w: number; readonly h: number };

/** A rectangle on whole device pixels, at least one tall. */
function rect(scene: Scene, { x, y, w, h }: Area) {
  const r = scene.ratio;
  const top = Math.round(y * r);
  const bottom = Math.max(top + 1, Math.round((y + h) * r));
  const left = Math.round(x * r);
  scene.context.fillRect(left / r, top / r, Math.max(1, Math.round(w * r)) / r, (bottom - top) / r);
}

function each(scene: Scene, draw: (mark: NavMark, y: number, h: number) => void) {
  for (const mark of scene.marks) {
    const at = scene.boxes.get(mark.key);
    if (at !== undefined) {
      draw(mark, scene.offset + at.top * scene.scale, at.height * scene.scale);
    }
  }
}

/** The ink, as an rgba-free fill: colour with the alpha applied through the context. */
function ink(scene: Scene, alpha: number) {
  scene.context.fillStyle = scene.palette.ink;
  scene.context.globalAlpha = alpha;
}

function paint(scene: Scene, kind: NavKind, alpha: number) {
  scene.context.fillStyle = scene.palette.kinds[kind];
  scene.context.globalAlpha = alpha;
}

/** A line every three pixels, two of ink and one of gap: a one-pixel line blurs to grey at 1x. */
const PITCH = 3;
const LINE = 2;
/** The widest and narrowest a word is drawn, in pixels, and the gap between two. */
const WORD = [3, 9] as const;
const GAP = 2;
/**
 * Seed offsets that keep `noise`'s streams apart: word `w` of line `i` draws from `i * WORD_STRIDE + w`, a line's
 * length from `i + LINE_SALT`, so word widths and line lengths do not repeat each other.
 */
const WORD_STRIDE = 31;
const LINE_SALT = 977;

/**
 * Line `i` of the row `key`, from `x`, `lane` wide at most: words of seeded widths with gaps, the last line of a
 * paragraph short. The word-and-gap rhythm is what makes a block read as text at a glance, as in VS Code's minimap.
 */
function text(
  scene: Scene,
  line: { readonly key: string; readonly i: number; readonly short: boolean },
  { x, y, lane }: { readonly x: number; readonly y: number; readonly lane: number },
) {
  const { key, i, short } = line;
  const end = x + lane * lineFill(key, i, short);
  let at = x;
  for (let w = 0; at < end; w++) {
    const width = Math.min(
      end - at,
      WORD[0] + (WORD[1] - WORD[0]) * noise(key, i * WORD_STRIDE + w),
    );
    rect(scene, { h: LINE, w: width, x: at, y });
    at += width + GAP;
  }
}

/** How much of its lane line `i` of the row `key` fills: most of it, or a short last line of a paragraph. */
function lineFill(key: string, i: number, short: boolean): number {
  return short ? 0.25 + 0.4 * noise(key, i + LINE_SALT) : 0.8 + 0.2 * noise(key, i + LINE_SALT);
}

/**
 * The row `mark` as lines of text over `area` (its `w` the lane), right aligned as a bubble when `right`; `alpha` is
 * the opening line's and the others'.
 */
function paragraph(
  scene: Scene,
  mark: NavMark,
  area: Area,
  look: { readonly right: boolean; readonly alpha: readonly [number, number] },
) {
  const { x, y, w: lane, h } = area;
  const lines = Math.max(1, Math.floor(h / PITCH));
  // Skip the hidden part of even a single very tall row. Keep the original line index for its texture and alpha.
  const pad = 1 / scene.ratio; // Rounding can move an edge by a device pixel.
  const first = Math.max(0, Math.ceil((-y - LINE - pad) / PITCH));
  const last = Math.min(lines, Math.ceil((scene.column - y + pad) / PITCH));
  for (let i = first; i < last; i++) {
    scene.context.globalAlpha = i === 0 ? look.alpha[0] : look.alpha[1];
    const short = lines > 1 && i === lines - 1;
    // Right aligned, as the bubble is: the line ends at the lane's edge.
    const from = look.right ? x + lane - lane * lineFill(mark.key, i, short) : x;
    text(scene, { i, key: mark.key, short }, { lane, x: from, y: y + i * PITCH });
  }
}

/** The lane at the right the glyphs sit in, 8px wide like their paths; the body ends before it. */
const LANE = 8;
const GLYPH_STROKE = 1.5;
/** The body's room: its left margin, and the gap between its end and the lane. */
const BODY_LEFT = 2;
const BODY_GAP = 3;

/** The body's width in a map `width` wide: what is left between the left margin and the lane. */
const bodyOf = (width: number) => Math.max(1, width - BODY_LEFT - BODY_GAP - LANE);

/** Each moment's shape in the lane, in its colour, at the top of its row: drawn after the body, over any wash. */
function glyphs(scene: Scene) {
  const { context, palette } = scene;
  context.globalAlpha = 1;
  context.lineWidth = GLYPH_STROKE;
  each(scene, (mark, y) => {
    const glyph = MARK_GLYPH[mark.kind];
    if (glyph === undefined) {
      return;
    }
    const top = Math.round(y * scene.ratio) / scene.ratio;
    const edge = glyph.ring ? GLYPH_STROKE / 2 : 0;
    if (top - edge >= scene.column || top + LANE + edge <= 0) {
      return;
    }
    const shape = new Path2D(glyph.d);
    context.fillStyle = palette.kinds[mark.kind];
    context.strokeStyle = palette.kinds[mark.kind];
    context.save();
    context.translate(scene.width - LANE, top);
    if (glyph.ring) {
      context.stroke(shape);
    } else {
      context.fill(shape);
    }
    context.restore();
  });
}

/** Texture, with colour where VS Code puts it: a wash over the rows that matter. */
function code(scene: Scene) {
  const { width } = scene;
  const body = bodyOf(width);
  const indent = Math.round(body * 0.2);
  each(scene, (mark, y, h) => {
    if (mark.kind === "update") {
      ink(scene, 0.4);
      paragraph(scene, mark, { h, w: body, x: BODY_LEFT, y }, { alpha: [0.4, 0.4], right: false });
      return;
    }
    if (isUser(mark.kind)) {
      paint(scene, mark.kind, 1);
      paragraph(
        scene,
        mark,
        { h, w: body - indent, x: BODY_LEFT + indent, y },
        { alpha: [0.95, 0.95], right: true },
      );
      return;
    }
    paint(scene, mark.kind, 0.2);
    rect(scene, { h: Math.max(4, h + 2), w: width - LANE - 1, x: 0, y: y - 1 });
    paint(scene, mark.kind, 1);
    paragraph(
      scene,
      mark,
      { h: Math.max(h, 4), w: body, x: BODY_LEFT, y },
      { alpha: [1, 0.7], right: false },
    );
  });
}

/** Solid soft blocks with a gap between them, as a document minimap of block structure does. */
function blocks(scene: Scene) {
  const { width, ratio } = scene;
  const body = bodyOf(width);
  const gap = 1;
  each(scene, (mark, y, h) => {
    const height = Math.max(2, h - gap);
    scene.context.beginPath();
    const r = Math.min(2, height / 2);
    const place = (x: number, w: number) => {
      const top = Math.round(y * ratio) / ratio;
      scene.context.roundRect(Math.round(x * ratio) / ratio, top, w, height, r);
    };
    if (isUser(mark.kind)) {
      const indent = body * 0.3;
      paint(scene, mark.kind, 0.7);
      place(BODY_LEFT + indent, body - indent);
    } else if (mark.kind === "update") {
      ink(scene, 0.2);
      place(BODY_LEFT, body * 0.75);
    } else {
      paint(scene, mark.kind, 0.65);
      place(BODY_LEFT, body);
    }
    scene.context.fill();
  });
}

const DRAW: Record<MinimapLook, (scene: Scene) => void> = { blocks, code };

/** Draws `scene` in `look` on a cleared canvas. */
export function drawLook(look: MinimapLook, scene: Scene): void {
  scene.context.clearRect(0, 0, scene.width, scene.column);
  DRAW[look](scene);
  glyphs(scene);
  scene.context.globalAlpha = 1;
}
