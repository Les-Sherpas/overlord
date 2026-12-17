/**
 * The bridge's behaviour, inside an artifact page (spec §5, "The bridge"): it sets `data-overlord-scheme` on the root
 * from its URL, then from the viewer's `overlord:scheme`; it reports a text selection once it settles (mouse up, or a
 * pause, which a long press or Shift+Arrows needs) and says when it collapses (`overlord:unselect`); while the viewer has
 * Cite element on (`overlord:citeElement`), it outlines the hovered element under a crosshair cursor and reports a click
 * on it instead of doing it. While the review is over (`overlord:readOnly`), a form, a field or an editable element
 * takes no press, click, typing or submit, and the rest of the page still scrolls and selects. The viewer drops the
 * page's selection with `overlord:clearSelection`. Every report carries
 * the `artifact_load_token` of its URL, as lavish's SDK does, so the viewer tells frames apart. It says `overlord:ready`
 * once it runs, which tells the viewer the proxy served the page, and hands Escape and the dock's fold shortcut to the
 * viewer, since a key pressed in the frame never reaches the app. No dependency: it runs in the artifact's own page.
 */
import {
  CITE_ELEMENT,
  CLEAR_SELECTION,
  ELEMENT,
  type FrameRect,
  KEY,
  type Picked,
  READ_ONLY,
  READY,
  SCHEME,
  SELECTION,
  UNSELECT,
} from "@overlord/core/artifacts/kit/messages";
import { forwardAppShortcuts, fromParent, setSchemeAttribute } from "../../../components/frameKit";

/** The most characters a report quotes. */
const MAX_TEXT = 2000;
/** How the hovered element shows while Cite element is on. */
// i18n-ignore: CSS
const OUTLINE = "2px solid var(--color-primary, currentColor)";
/** The cursor of a page whose elements are being picked, over the page's own cursors. */
// i18n-ignore: CSS
const PICK_CURSOR = "*{cursor:crosshair !important}";
/** What of a read-only page takes no input: its forms, their fields, and any field or editable element outside one. */
// i18n-ignore: a selector
const READ_ONLY_TARGETS = "form, input, textarea, select, [contenteditable]";
/** A read-only page's forms show they take no input. */
// i18n-ignore: CSS
const READ_ONLY_CURSOR = `:is(${READ_ONLY_TARGETS}), :is(${READ_ONLY_TARGETS}) *{cursor:not-allowed !important}`;
/** How long a selection holds still before it is reported: a drag, or a Shift+Arrow run, reports once it stops. */
const SELECTION_SETTLE_MS = 250;

type Post = (type: string, picked: Picked) => void;

function unique(doc: Document, selector: string): boolean {
  try {
    return doc.querySelectorAll(selector).length === 1;
  } catch {
    return false;
  }
}

/** One step of a path: the tag, numbered when a sibling shares it. */
function stepOf(el: Element): string {
  const tag = el.localName;
  const same = [...(el.parentElement?.children ?? [])].filter((child) => child.localName === tag);
  return same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(el) + 1})` : tag;
}

/**
 * `el`'s selector, the shortest one that matches `el` alone: its `#id` when no other element has it; else the last steps
 * of its path of `tag:nth-of-type` steps, as few as match it alone, counted from the nearest ancestor whose unique `#id`
 * starts the path, or from the root (`html > …`, unique by construction). `html` for the root. It is never cut: a
 * citation's marker carries it whole, so it resolves wherever it is read.
 */
export function selectorOf(el: Element): string {
  const doc = el.ownerDocument;
  if (el === doc.documentElement) {
    return "html";
  }
  const steps: string[] = [];
  let node: Element | null = el;
  while (node !== null) {
    const id = node.id === "" ? null : `#${CSS.escape(node.id)}`;
    if (id !== null && unique(doc, id)) {
      return [id, ...steps].join(" > ");
    }
    steps.unshift(stepOf(node));
    const path = steps.join(" > ");
    if (unique(doc, path)) {
      return path;
    }
    node = node.parentElement;
  }
  return steps.join(" > ");
}

function rectOf(box: DOMRect | FrameRect): FrameRect {
  return { height: box.height, width: box.width, x: box.x, y: box.y };
}

/** The words `el` shows, as `selection.toString()` would quote them: no script, style or template text. */
function textOf(el: Element): string {
  const walker = el.ownerDocument.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  let text = "";
  let node = walker.nextNode();
  while (node !== null && text.length <= MAX_TEXT) {
    if (node.parentElement?.closest("script, style, noscript, template") == null) {
      text += ` ${node.textContent ?? ""}`.replace(/\s+/gu, " ");
    }
    node = walker.nextNode();
  }
  return text.trim().slice(0, MAX_TEXT);
}

function setScheme(doc: Document, scheme: unknown): void {
  setSchemeAttribute(doc, scheme === "dark" ? "dark" : "light");
}

/** What the document's selection holds, when there is one with words in it. */
function selectionOf(doc: Document): Picked | null {
  const selection = doc.getSelection();
  if (selection === null || selection.isCollapsed || selection.rangeCount === 0) {
    return null;
  }
  const text = selection.toString().trim().slice(0, MAX_TEXT);
  const range = selection.getRangeAt(0);
  const container = range.commonAncestorContainer;
  const el =
    container.nodeType === Node.ELEMENT_NODE ? (container as Element) : container.parentElement;
  if (text === "" || el === null) {
    return null;
  }
  return {
    rect: rectOf(range.getBoundingClientRect()),
    selector: selectorOf(el),
    tag: el.localName,
    text,
  };
}

/** An element with an inline style: HTML's, and SVG's. */
type Styled = HTMLElement | SVGElement;

/** Cite element's hover outline: one element at a time, its own inline outline put back. */
function hoverOutline() {
  let hovered: { readonly el: Styled; readonly outline: string } | null = null;
  const clear = (): void => {
    if (hovered !== null) {
      hovered.el.style.outline = hovered.outline;
      hovered = null;
    }
  };
  const show = (el: Styled): void => {
    clear();
    hovered = { el, outline: el.style.outline };
    el.style.outline = OUTLINE;
  };
  return { clear, show };
}

/** A style sheet `css` the page holds while on: Cite element's crosshair, a read-only page's cursor. */
function pageStyle(doc: Document, css: string) {
  let style: HTMLStyleElement | null = null;
  return (on: boolean): void => {
    if (on && style === null) {
      style = doc.createElement("style");
      style.textContent = css;
      doc.head.append(style);
    } else if (!on && style !== null) {
      style.remove();
      style = null;
    }
  };
}

/**
 * The selection's reports: once it settles (mouse up, or a pause: a long press or Shift+Arrows has no mouse up), and
 * its going once it collapses; the same selection is not reported twice. Nothing while `citing()`: Cite element is on.
 */
function selectionReports(doc: Document, citing: () => boolean, post: Post, unselect: () => void) {
  let pressed = false;
  let settle = 0;
  let reported = "";
  const report = (): void => {
    window.clearTimeout(settle);
    const picked = citing() ? null : selectionOf(doc);
    if (picked === null) {
      return;
    }
    const key = JSON.stringify(picked);
    if (key !== reported) {
      reported = key;
      post(SELECTION, picked);
    }
  };
  return {
    /** The mouse went down: a selection being dragged is not reported until it comes up. */
    press: (): void => {
      pressed = true;
    },
    /** The mouse came up: the selection is reported now. */
    release: (): void => {
      pressed = false;
      report();
    },
    /** The selection changed: its going is reported now, a new one once it settles. */
    change: (): void => {
      window.clearTimeout(settle);
      if (citing()) {
        return;
      }
      if (doc.getSelection()?.isCollapsed ?? true) {
        if (reported !== "") {
          reported = "";
          unselect();
        }
      } else if (!pressed) {
        settle = window.setTimeout(report, SELECTION_SETTLE_MS);
      }
    },
    /** Drops a report still waiting to settle. */
    stop: (): void => window.clearTimeout(settle),
  };
}

/** Installs the bridge on `win`, reporting to `parent`; the returned function removes it (tests). */
export function install(win: Window, parent: Window = win.parent): () => void {
  const doc = win.document;
  const query = new URL(win.location.href).searchParams;
  const token = query.get("artifact_load_token") ?? "";
  const post: Post = (type, picked) =>
    parent.postMessage({ ...picked, artifact_load_token: token, type }, "*");
  const stop = new AbortController();
  const { signal } = stop;
  const outline = hoverOutline();
  const cursor = pageStyle(doc, PICK_CURSOR);
  const readOnlyCursor = pageStyle(doc, READ_ONLY_CURSOR);
  let citing = false;
  let readOnly = false;
  const selection = selectionReports(
    doc,
    () => citing,
    post,
    () => parent.postMessage({ artifact_load_token: token, type: UNSELECT }, "*"),
  );
  /** What each of the parent's messages (`{type, scheme?, on?}`) does, by its `type`. */
  const onMessage = new Map<unknown, (message: Record<string, unknown>) => void>([
    [SCHEME, (message) => setScheme(doc, message["scheme"])],
    [
      CITE_ELEMENT,
      (message) => {
        citing = message["on"] === true;
        outline.clear();
        cursor(citing);
      },
    ],
    [CLEAR_SELECTION, () => doc.getSelection()?.removeAllRanges()],
    [
      READ_ONLY,
      (message) => {
        readOnly = message["on"] === true;
        readOnlyCursor(readOnly);
      },
    ],
  ]);
  parent.postMessage({ artifact_load_token: token, type: READY }, "*");
  setScheme(doc, query.get("overlord_scheme"));
  win.addEventListener(
    "message",
    (event) => {
      const message = fromParent(event, parent);
      if (message !== null) {
        onMessage.get(message["type"])?.(message);
      }
    },
    { signal },
  );
  forwardAppShortcuts(doc, signal, (key) =>
    parent.postMessage({ ...key, artifact_load_token: token, type: KEY }, "*"),
  );
  doc.addEventListener("mousedown", selection.press, { capture: true, signal });
  doc.addEventListener("mouseup", selection.release, { signal });
  doc.addEventListener("selectionchange", selection.change, { signal });
  doc.addEventListener(
    "mouseover",
    (event) => {
      if (citing && (event.target instanceof HTMLElement || event.target instanceof SVGElement)) {
        outline.show(event.target);
      }
    },
    { capture: true, signal },
  );
  // Whatever else would act on the element while Cite element is on: only the click is reported.
  for (const type of ["pointerdown", "mousedown", "auxclick", "dblclick", "submit"]) {
    doc.addEventListener(
      type,
      (event) => {
        if (citing) {
          event.preventDefault();
          event.stopPropagation();
        }
      },
      { capture: true, signal },
    );
  }
  // A read-only page's forms: a press would focus a field or open a select, a click tick a box or run a button, typing
  // fill a field, a submit send an answer the viewer would drop anyway.
  for (const type of ["pointerdown", "mousedown", "click", "dblclick", "beforeinput", "submit"]) {
    doc.addEventListener(
      type,
      (event) => {
        if (
          readOnly &&
          !citing &&
          event.target instanceof Element &&
          event.target.closest(READ_ONLY_TARGETS) !== null
        ) {
          event.preventDefault();
          event.stopPropagation();
        }
      },
      { capture: true, signal },
    );
  }
  doc.addEventListener(
    "click",
    (event) => {
      if (!citing || !(event.target instanceof Element)) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      const el = event.target;
      post(ELEMENT, {
        rect: rectOf(el.getBoundingClientRect()),
        selector: selectorOf(el),
        tag: el.localName,
        text: textOf(el),
      });
    },
    { capture: true, signal },
  );
  return () => {
    selection.stop();
    outline.clear();
    cursor(false);
    readOnlyCursor(false);
    stop.abort();
  };
}
