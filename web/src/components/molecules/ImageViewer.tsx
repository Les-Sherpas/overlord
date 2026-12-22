/**
 * Every picture the app shows opens here: the image as large as the viewport allows (a small one scaled up), and
 * Expand to true full screen on black (the Fullscreen API where it exists; the layout alone fills the screen where it
 * does not, iOS included). Pinch, wheel and drag zoom and pan 1×–4× in both; a double-click or a double-tap expands,
 * then toggles fit ↔ 100 %. `F` expands and exits; Esc exits full screen, then closes; a swipe down exits full screen.
 */
import { Dialog as DialogPrimitive } from "@base-ui/react/dialog";
import { fileName } from "@overlord/core/imageViewer/fileName";
import {
  fitRatio,
  isDoubleTap,
  isSwipeDown,
  MAX_SCALE,
  type Point,
  type Size,
  type Tap,
  zoomAbout,
  zoomLabel,
  zoomTarget,
} from "@overlord/core/imageViewer/gestures";
import { cn } from "cn";
import { DownloadIcon, ExternalLinkIcon, Maximize2Icon, Minimize2Icon, XIcon } from "lucide-react";
import {
  type PointerEvent,
  type ReactNode,
  type RefObject,
  useEffect,
  useRef,
  useState,
} from "react";
import { useHotkeys } from "react-hotkeys-hook";
import {
  type ReactZoomPanPinchRef,
  TransformComponent,
  TransformWrapper,
} from "react-zoom-pan-pinch";
import { Button } from "@/components/atoms/Button";
import { revokingUrl } from "@/lib/blobUrl";
import { singleKey } from "@/lib/keys";
import { postNotice } from "@/lib/notify";

/** How long a double-click zoom (fit ↔ 100 %) takes to travel. */
const ZOOM_ANIMATION_MS = 200;

/** A `data:` URI's bytes, decoded here: the panel's CSP (`connect-src 'self'`) refuses a `fetch` of one. */
function dataBlob(src: string): Blob {
  const comma = src.indexOf(",");
  const header = src.slice(5, comma);
  const payload = src.slice(comma + 1);
  if (/;base64$/iu.test(header)) {
    return new Blob([Uint8Array.from(atob(payload), (c) => c.charCodeAt(0))], {
      type: header.slice(0, -7),
    });
  }
  return new Blob([decodeURIComponent(payload)], { type: header });
}

async function download(src: string, name: string): Promise<void> {
  try {
    const a = document.createElement("a");
    if (src.startsWith("blob:")) {
      // The browser knows the object's MIME type; fetching its URL here would be blocked by CSP.
      a.href = src;
      a.download = fileName(name, null);
    } else {
      let blob: Blob;
      if (src.startsWith("data:")) {
        blob = dataBlob(src);
      } else {
        const res = await fetch(src);
        if (!res.ok) {
          throw new Error(`HTTP ${res.status}`);
        }
        blob = await res.blob();
      }
      a.href = revokingUrl(blob);
      a.download = fileName(name, blob.type);
    }
    a.click();
  } catch {
    postNotice({ area: "Files", kind: "error", title: "Couldn't read the image" });
  }
}

/** Open on the click itself and keep the original bytes in an image, never as the new tab's document. */
function openOriginal(src: string, name: string): void {
  const tab = window.open("about:blank", "_blank");
  if (tab === null) {
    postNotice({ area: "Files", kind: "error", title: "Couldn't open a new tab" });
    return;
  }
  tab.opener = null;
  const doc = tab.document;
  doc.title = name;
  const image = doc.createElement("img");
  image.alt = name;
  image.referrerPolicy = "no-referrer";
  image.addEventListener(
    "error",
    () => {
      tab.close();
      postNotice({ area: "Files", kind: "error", title: "Couldn't read the image" });
    },
    { once: true },
  );
  image.src = new URL(src, document.baseURI).href;
  doc.body.append(image);
}

/** The stage's size, live. */
function useSize(ref: RefObject<HTMLElement | null>): Size {
  const [size, setSize] = useState<Size>({ h: 0, w: 0 });
  useEffect(() => {
    const el = ref.current;
    // jsdom has no ResizeObserver: the stage then stays unmeasured and the picture unsized.
    if (el === null || typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(([entry]) => {
      if (entry !== undefined) {
        setSize({ h: entry.contentRect.height, w: entry.contentRect.width });
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [ref]);
  return size;
}

/**
 * A picture that opens in the viewer: `children` is what the trigger shows (a thumbnail, an inline picture), the
 * trigger a button named `Open {name} full size`.
 */
export function ViewableImage({
  src,
  name,
  className,
  children,
}: {
  readonly src: string;
  readonly name: string;
  readonly className?: string;
  readonly children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  return (
    <ImageViewerDialog name={name} onOpenChange={setOpen} open={open} src={src}>
      <DialogPrimitive.Trigger
        aria-label={`Open ${name.toLowerCase()} full size`}
        className={cn(
          "rounded-md outline-none focus-visible:ring-3 focus-visible:ring-ring/50",
          className,
        )}
      >
        {children}
      </DialogPrimitive.Trigger>
    </ImageViewerDialog>
  );
}

/**
 * The viewer, opened and closed by its owner: for a picture whose trigger the app does not draw (a lens frame's picture,
 * which the frame posts). `children` may hold a `DialogPrimitive.Trigger`.
 */
export function ImageViewerDialog({
  src,
  name,
  open,
  onOpenChange,
  children,
}: {
  readonly src: string;
  readonly name: string;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly children?: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  return (
    <DialogPrimitive.Root
      onOpenChange={(next, details) => {
        if (!next && expanded && details.reason === "escape-key") {
          details.cancel();
          setExpanded(false);
          return;
        }
        onOpenChange(next);
        if (!next) {
          setExpanded(false);
        }
      }}
      open={open}
    >
      {children}
      <DialogPrimitive.Portal>
        <Viewer expanded={expanded} name={name} setExpanded={setExpanded} src={src} />
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}

/** Native full screen follows `expanded`; the browser's own Esc (which never reaches the page) leaves it. */
function useFullscreenSync(
  popup: RefObject<HTMLElement | null>,
  expanded: boolean,
  setExpanded: (on: boolean) => void,
): void {
  useEffect(() => {
    const el = popup.current;
    if (el === null) {
      return;
    }
    if (expanded && document.fullscreenElement !== el) {
      el.requestFullscreen?.().catch(() => undefined);
    }
    if (!expanded && document.fullscreenElement === el) {
      document.exitFullscreen().catch(() => undefined);
    }
    const left = () => {
      if (expanded && document.fullscreenElement === null) {
        setExpanded(false);
      }
    };
    document.addEventListener("fullscreenchange", left);
    return () => document.removeEventListener("fullscreenchange", left);
  }, [popup, expanded, setExpanded]);
}

function Viewer({
  src,
  name,
  expanded,
  setExpanded,
}: {
  readonly src: string;
  readonly name: string;
  readonly expanded: boolean;
  readonly setExpanded: (on: boolean) => void;
}) {
  const popup = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const stage = useRef<HTMLDivElement>(null);
  const zoom = useRef<ReactZoomPanPinchRef>(null);
  const tap = useRef<Tap | null>(null);
  const swipe = useRef<Point | null>(null);
  const room = useSize(stage);
  const [natural, setNatural] = useState<Size | null>(null);
  const [said, setSaid] = useState("Fit");

  // The fitted size: the whole image in the stage, scaled up or down, aspect kept.
  const ratio = fitRatio(natural, room);
  const fitted = natural === null ? null : { h: natural.h * ratio, w: natural.w * ratio };

  useEffect(() => {
    if (ratio > 0) {
      void zoom.current?.centerView(1, 0);
      setSaid("Fit");
    }
  }, [ratio]);

  useFullscreenSync(popup, expanded, setExpanded);

  const sayZoom = (scale: number) => setSaid(zoomLabel(scale, ratio));

  /** A double-click or double-tap at `(x, y)`: expand, or, expanded, toggle fit ↔ 100 % (2× when 100 % is near fit). */
  const doubled = (x: number, y: number) => {
    if (!expanded) {
      setExpanded(true);
      return;
    }
    const z = zoom.current;
    const box = stage.current?.getBoundingClientRect();
    if (z === null || box === undefined || ratio === 0) {
      return;
    }
    const { scale, positionX, positionY } = z.state;
    if (scale > 1.01) {
      void z.centerView(1, ZOOM_ANIMATION_MS);
      setSaid("Fit");
      return;
    }
    const target = zoomTarget(ratio);
    const to = zoomAbout({ x: positionX, y: positionY }, scale, target, {
      x: x - box.left,
      y: y - box.top,
    });
    void z.setTransform(to.x, to.y, target, ZOOM_ANIMATION_MS);
    sayZoom(target);
  };

  const onPointerDown = (event: PointerEvent) => {
    if (event.pointerType === "touch") {
      swipe.current = { x: event.clientX, y: event.clientY };
    }
  };
  const onPointerUp = (event: PointerEvent) => {
    if (event.pointerType !== "touch") {
      return;
    }
    const start = swipe.current;
    swipe.current = null;
    const at = { x: event.clientX, y: event.clientY };
    if (expanded && isSwipeDown(start, at, zoom.current?.state.scale ?? 1)) {
      setExpanded(false);
      return;
    }
    const now = event.timeStamp;
    if (isDoubleTap(tap.current, at, now)) {
      tap.current = null;
      doubled(at.x, at.y);
      return;
    }
    tap.current = { ...at, t: now };
  };

  // `F` anywhere while the viewer is open (focus may sit on the page behind until the popup takes it), not in a field,
  // while the owner keeps one-key shortcuts on.
  useHotkeys(
    "f",
    (event) => {
      event.preventDefault();
      setExpanded(!expanded);
    },
    { enabled: singleKey, ignoreModifiers: true, useKey: true },
  );

  const bar = expanded
    ? "absolute inset-x-0 top-0 z-float bg-gradient-to-b from-black/70 to-transparent text-white"
    : "border-b bg-card text-card-foreground";
  const action = expanded ? "text-white hover:bg-white/15 hover:text-white" : "";
  return (
    <>
      <DialogPrimitive.Backdrop
        className={cn("fixed inset-0 z-overlay", expanded ? "bg-black" : "bg-background/95")}
      />
      <DialogPrimitive.Popup
        className={cn(
          "fixed inset-0 z-overlay flex h-dvh w-dvw flex-col outline-none",
          expanded ? "bg-black" : "bg-background/95",
        )}
        data-expanded={expanded ? "" : undefined}
        initialFocus={close}
        ref={popup}
      >
        <div
          className={cn(
            "flex items-center gap-1 px-3 py-2 pt-[max(0.5rem,env(safe-area-inset-top))]",
            bar,
          )}
        >
          <DialogPrimitive.Title className="min-w-0 flex-1 truncate text-sm font-medium">
            {name}
          </DialogPrimitive.Title>
          <span aria-live="polite" className="sr-only">
            {said}
          </span>
          <Button
            aria-label={`Download ${name}`}
            className={action}
            onClick={() => void download(src, name)}
            size="control"
            iconOnly
            title="Download"
            variant="ghost"
          >
            <DownloadIcon />
          </Button>
          <Button
            aria-label={`Open ${name} in a new tab`}
            className={action}
            onClick={() => openOriginal(src, name)}
            size="control"
            iconOnly
            title="Open original"
            variant="ghost"
          >
            <ExternalLinkIcon />
          </Button>
          <Button
            aria-label={expanded ? "Exit full screen" : "Expand to full screen"}
            className={action}
            onClick={() => setExpanded(!expanded)}
            size="control"
            iconOnly
            title={expanded ? "Exit full screen (F)" : "Expand (F)"}
            variant="ghost"
          >
            {expanded ? <Minimize2Icon /> : <Maximize2Icon />}
          </Button>
          <DialogPrimitive.Close
            aria-label="Close"
            ref={close}
            render={
              <Button className={action} size="control" iconOnly title="Close" variant="ghost" />
            }
          >
            <XIcon />
          </DialogPrimitive.Close>
        </div>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: gestures on the picture; every action has a button and a key. */}
        <div
          className="relative min-h-0 flex-1 touch-none"
          onDoubleClick={(event) => doubled(event.clientX, event.clientY)}
          onPointerDown={onPointerDown}
          onPointerUp={onPointerUp}
          ref={stage}
        >
          <TransformWrapper
            centerOnInit
            doubleClick={{ disabled: true }}
            maxScale={MAX_SCALE}
            minScale={1}
            onPinchStop={(ref) => sayZoom(ref.state.scale)}
            onWheelStop={(ref) => sayZoom(ref.state.scale)}
            ref={zoom}
            wheel={{ step: 0.2 }}
          >
            <TransformComponent wrapperStyle={{ height: "100%", width: "100%" }}>
              <img
                alt={name}
                draggable={false}
                onLoad={(event) =>
                  setNatural({
                    h: event.currentTarget.naturalHeight,
                    w: event.currentTarget.naturalWidth,
                  })
                }
                src={src}
                style={
                  fitted === null
                    ? { opacity: 0 }
                    : { height: fitted.h, maxWidth: "none", width: fitted.w }
                }
              />
            </TransformComponent>
          </TransformWrapper>
        </div>
      </DialogPrimitive.Popup>
    </>
  );
}
