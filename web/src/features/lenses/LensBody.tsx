import {
  LENS_BRIDGE,
  LENS_RESPONSE,
  type LensRequest,
  lensRequestOf,
} from "@overlord/core/lenses/bridge";
import {
  isLensReady,
  LENS_ANNOTATE,
  LENS_DOCUMENT,
  LENS_FRAME_URL,
  LENS_THEME,
  type LensTheme,
  lensBaseSheet,
  lensDocument,
  lensElementOf,
  lensHeightOf,
  lensImageOf,
  lensLoopGuard,
} from "@overlord/core/lenses/frame";
import { THEME_TOKENS } from "@overlord/core/theme/themeTokens";
import { cn } from "cn";
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { ImageViewerDialog } from "@/components/molecules/ImageViewer";
import { lensPage } from "@/features/agentation/agentationClient";
import {
  AnnotateToggle,
  LazyMockupAnnotationPopup,
  type MockupPick,
} from "@/features/agentation/MockupAnnotator";
import { LENS_KIT_SHEET } from "./lensKit";

/** Before the frame reports its height: about four lines of text, so a lens does not jump from nothing. */
const FIRST_HEIGHT = 96;

/**
 * Where a lens is drawn, and how tall it may be there. The frame is always as tall as its content and never scrolls
 * itself; what holds it scrolls (the reader, the chat, the dashboard card's body). `foldAtRem`: past this height (and a
 * quarter more, so a fold never hides a few lines) the lens is folded at it, faded out, with "Show all" under it.
 * `still`: the frame takes its new height at once instead of easing to it, where layout motion would hurt.
 */
export const LENS_HOSTS = {
  /** In the chat flow: a generous fold, so a long table does not bury the conversation; still, as the transcript is. */
  chat: { foldAtRem: 40, still: true },
  /** On a dashboard card: whole; the card's body scrolls inside its tile. */
  dashboard: { foldAtRem: null, still: false },
  /** Under a pinned message in the Pins list: a short fold, the list holds many. */
  pin: { foldAtRem: 20, still: false },
  /** A Questions or Blockers reader: the lens is the content, whole; the reader scrolls. */
  reader: { foldAtRem: null, still: false },
} as const satisfies Record<string, { foldAtRem: number | null; still: boolean }>;

export type LensHost = keyof typeof LENS_HOSTS;

/** A fold shows its lens whole only past this ratio of the fold's height: folding off a few lines helps nobody. */
const FOLD_SLACK = 1.25;

/** The theme as the page resolves it where the frame sits: inside `.reading`, the chat's own tokens apply. */
function themeAt(element: Element): LensTheme {
  const style = getComputedStyle(element);
  const read = (property: string) => style.getPropertyValue(property).trim();
  return {
    colours: Object.fromEntries(THEME_TOKENS.map((token) => [token, read(`--${token}`)])),
    scheme: document.documentElement.classList.contains("dark") ? "dark" : "light",
    text: {
      family: read("--reading-font") || style.fontFamily,
      leading: read("--chat-leading"),
      mono: read("--font-mono"),
      size: read("--chat-label"),
    },
  };
}

/**
 * The only way a lens's HTML is drawn: in a frame that runs its scripts and nothing else. `sandbox="allow-scripts"`
 * alone gives it an opaque origin, so it reads none of this app's storage or cookies and cannot reach its DOM or submit
 * forms, and the CSP closes the network (`LENS_CSP`; `overlord.fetch` goes through the host to overlordd). The frame
 * loads the shell (`LENS_FRAME_URL`, its own CSP; a `srcdoc` would inherit the page's and run no script) and is handed
 * the lens's document when the shell says it is ready (`LENS_READY`, `LENS_DOCUMENT`); a new `html` loads a new shell.
 * The buttons are never in the body: the host draws them outside
 * the frame (`LensMessage`). The body is drawn on the chat's theme (`lensBaseSheet`), a change of theme is posted to the
 * frame without reloading it, and the frame is exactly as tall as its content, which it reports each time it changes
 * (`LENS_HEIGHT`); `host` says whether it folds there (`LENS_HOSTS`). A picture the frame posts (`LENS_IMAGE`) opens
 * full size in the app's image viewer. `lensId` names the frame (`data-lens-id`) for Agentation's notes on the panel.
 * `annotate` (the workspace's project, with the Agentation flag on): the document carries the element picker, and an
 * Annotate toggle above the frame has a click on an element open Agentation's comment popup, whose note goes to the
 * session of `overlord://lens/<lensId>`.
 */
export function LensBody({
  html,
  title,
  host,
  lensId,
  annotate,
  onRequest,
}: {
  readonly html: string;
  readonly title: string;
  readonly host: LensHost;
  readonly lensId?: string;
  readonly annotate?: string | undefined;
  /** Set for a lens: the frame gets `window.overlord`, and each request it posts is handed here with how to answer it. */
  readonly onRequest?: (
    request: LensRequest,
    reply: (status: number, body: string, headers?: Readonly<Record<string, string>>) => void,
  ) => void;
}) {
  const handler = useRef(onRequest);
  handler.current = onRequest;
  const bridged = onRequest !== undefined;
  const frame = useRef<HTMLIFrameElement>(null);
  // Each `html` (or bridge) gets a fresh shell: the frame is keyed by its generation, so the old document's scripts and
  // timers end with it.
  const annotatable = annotate !== undefined && lensId !== undefined;
  const [drawn, setDrawn] = useState({ annotatable, bridged, generation: 0, html });
  /** Annotate is on: the frame's picker reports clicks, and `annotation` is the element picked and awaiting its comment. */
  const [annotating, setAnnotating] = useState(false);
  const [annotation, setAnnotation] = useState<MockupPick | null>(null);
  /** The picker script shares the lens's document: a pick counts only while the user has Annotate on. */
  const annotatingNow = useRef(false);
  annotatingNow.current = annotating;
  if (drawn.html !== html || drawn.bridged !== bridged || drawn.annotatable !== annotatable) {
    setDrawn({ annotatable, bridged, generation: drawn.generation + 1, html });
    setAnnotating(false);
    setAnnotation(null);
  }
  /** The document the shell is handed once ready: the latest `html`, on the sheet the frame's place has then. */
  const documentFor = useRef<() => string>(() => "");
  documentFor.current = () =>
    lensDocument(html, sheet.current, LENS_KIT_SHEET, {
      annotate: annotatable,
      bridge: bridged ? LENS_BRIDGE : undefined,
    });
  /** The content's height as last reported; null until the frame first reports. */
  const [height, setHeight] = useState<number | null>(null);
  const shown = useRef<number | null>(null);
  const guard = useRef(lensLoopGuard());
  const [picture, setPicture] = useState<{ readonly src: string; readonly name: string } | null>(
    null,
  );
  const [unfolded, setUnfolded] = useState(false);
  const foldId = useId();
  const sheet = useRef("");
  const { foldAtRem, still } = LENS_HOSTS[host];

  // biome-ignore lint/correctness/useExhaustiveDependencies: each new shell (`drawn.generation`) starts a new guard
  useLayoutEffect(() => {
    if (frame.current === null) {
      return;
    }
    sheet.current = lensBaseSheet(themeAt(frame.current));
    // A new document may change height as often as it needs again.
    guard.current = lensLoopGuard();
  }, [drawn.generation]);

  useEffect(() => {
    frame.current?.contentWindow?.postMessage({ kind: LENS_ANNOTATE, on: annotating }, "*");
  }, [annotating]);

  useEffect(() => {
    const restyle = () => {
      const el = frame.current;
      if (el === null) {
        return;
      }
      const next = lensBaseSheet(themeAt(el));
      if (next !== sheet.current) {
        sheet.current = next;
        el.contentWindow?.postMessage({ kind: LENS_THEME, sheet: next }, "*");
      }
    };
    // The scheme is `<html>`'s class, a colour theme its inline style, the Reading settings its data attributes.
    const watch = new MutationObserver(restyle);
    watch.observe(document.documentElement, { attributes: true });
    const heard = (event: MessageEvent) => {
      const target = frame.current?.contentWindow;
      if (target === undefined || target === null || event.source !== target) {
        return;
      }
      if (isLensReady(event.data)) {
        target.postMessage({ html: documentFor.current(), kind: LENS_DOCUMENT }, "*");
        return;
      }
      const reported = lensHeightOf(event.data);
      if (reported !== null && reported !== shown.current && guard.current(event.timeStamp)) {
        shown.current = reported;
        setHeight(reported);
      }
      const picked = lensElementOf(event.data);
      const box = frame.current?.getBoundingClientRect();
      if (picked !== null && box !== undefined && annotatingNow.current) {
        setAnnotation({
          frameRect: { height: box.height, width: box.width, x: box.x, y: box.y },
          picked,
        });
      }
      const opened = lensImageOf(event.data);
      if (opened !== null) {
        setPicture(opened);
      }
      const request = lensRequestOf(event.data);
      if (request !== null) {
        handler.current?.(request, (status, body, headers) =>
          target.postMessage(
            { body, call: request.call, headers, kind: LENS_RESPONSE, status },
            "*",
          ),
        );
      }
    };
    window.addEventListener("message", heard);
    return () => {
      watch.disconnect();
      window.removeEventListener("message", heard);
    };
  }, []);

  // `rem` as the page sets its root font size now.
  const foldPx =
    foldAtRem === null
      ? null
      : foldAtRem * (Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 16);
  const folds = foldPx !== null && height !== null && height > foldPx * FOLD_SLACK;
  const folded = folds && !unfolded;
  return (
    <>
      {annotatable ? (
        <div className="flex justify-end">
          <AnnotateToggle
            onPressedChange={(on) => {
              setAnnotating(on);
              setAnnotation(null);
            }}
            pressed={annotating}
          />
        </div>
      ) : null}
      <div
        className={cn(
          "min-w-0 shrink-0",
          folded &&
            "overflow-hidden [mask-image:linear-gradient(to_bottom,black_calc(100%-3rem),transparent)]",
        )}
        data-lens-folded={folded ? "" : undefined}
        id={foldId}
        style={folded ? { maxHeight: foldPx } : undefined}
      >
        <iframe
          className={cn(
            "block w-full bg-transparent",
            height !== null &&
              !still &&
              "transition-[height] duration-(--motion-duration) ease-(--ease-out)",
          )}
          data-lens-id={lensId}
          key={drawn.generation}
          ref={frame}
          referrerPolicy="no-referrer"
          sandbox="allow-scripts"
          src={LENS_FRAME_URL}
          style={{ height: height ?? FIRST_HEIGHT }}
          title={title}
        />
      </div>
      {folds ? (
        <Button
          aria-controls={foldId}
          aria-expanded={unfolded}
          className="self-start"
          onClick={() => setUnfolded(!unfolded)}
          size="xs"
          variant="ghost"
        >
          {unfolded ? "Show less" : "Show all"}
        </Button>
      ) : null}
      {annotation === null || !annotatable ? null : (
        <LazyMockupAnnotationPopup
          onDone={() => setAnnotation(null)}
          page={lensPage(lensId)}
          pick={annotation}
          project={annotate}
        />
      )}
      {picture === null ? null : (
        <ImageViewerDialog
          name={picture.name}
          onOpenChange={(open) => {
            if (!open) {
              setPicture(null);
            }
          }}
          open
          src={picture.src}
        />
      )}
    </>
  );
}
