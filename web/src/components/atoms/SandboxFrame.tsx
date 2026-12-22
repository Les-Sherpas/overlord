import { cn } from "cn";
import { type ReactNode, type RefObject, useEffect, useLayoutEffect, useRef } from "react";

/** How long a loaded page may take to say it is ready: without it the proxy answered with an error page. */
export const READY_MS = 8000;

type Timer = { readonly src: string; readonly id: number } | null;

/** The key a frame hands to the app: the fields of a `KeyboardEvent` the app's shortcuts read. */
export type FrameKey = {
  readonly altKey: boolean;
  readonly code: string;
  readonly ctrlKey: boolean;
  readonly key: string;
  readonly metaKey: boolean;
  readonly shiftKey: boolean;
};

/** The pages drawn: the one on show, then the latest `src` loading beside it when they differ. */
function livePages(shown: string | null, src: string): readonly string[] {
  return shown === null || shown === src ? [src] : [shown, src];
}

function stopTimer(timer: RefObject<Timer>): void {
  if (timer.current !== null) {
    window.clearTimeout(timer.current.id);
    timer.current = null;
  }
}

/**
 * A page in a sandboxed frame, the mechanics artifacts and plugin screens share: an opaque origin (the `sandbox` list
 * never holds `allow-same-origin`), so the page reads nothing of the app. A new `src` loads in a second frame, hidden,
 * while the page shows as it was; once loaded it takes over (`onShown`: the caller holds which page shows, as `shown`).
 * A message of a page passes the caller's `read` (who may speak, with which token) before anything hears it; the
 * message that says the page is ready stops the ready timer, and a loaded page that never says it is reported to
 * `onFailed` after `READY_MS`. A key the page hands over (Escape, the dock's fold) is played again on the frame's
 * element, so the dock hears it. Only the hidden page loading beside the one on show is inert.
 */
export function SandboxFrame<M>({
  frame,
  pages,
  src,
  title,
  sandbox,
  shown,
  onShown,
  loading,
  read,
  isReady,
  keyOf,
  onMessage,
  onReady,
  onPageLoad,
  onLoad,
  onFailed,
  attributes,
}: {
  /** Extra attributes on every frame (a `data-…` that names what it shows). */
  readonly attributes?: Readonly<Record<`data-${string}`, string>> | undefined;
  /** Points at the frame on show; null until the first page has loaded. */
  readonly frame: RefObject<HTMLIFrameElement | null>;
  /** The live frames by `src`, for the caller to post to. */
  readonly pages: RefObject<Map<string, HTMLIFrameElement>>;
  readonly src: string;
  readonly title: string;
  /** The `sandbox` attribute's tokens. */
  readonly sandbox: string;
  /** The `src` of the page on show; null until the first page has loaded. */
  readonly shown: string | null;
  readonly onShown: (page: string) => void;
  /** Drawn over the frame until the first page has loaded. */
  readonly loading: ReactNode;
  /** `event` as a message of the page `page`, whose window is `win`; null for anything else. */
  readonly read: (event: MessageEvent, win: Window | null, page: string) => M | null;
  readonly isReady: (message: M) => boolean;
  /** The key `message` hands to the app, or null when it is not one. */
  readonly keyOf: (message: M) => FrameKey | null;
  /** Hears every other message, from any live page: `from` is the page's `src`, `win` its window. */
  readonly onMessage: (message: M, from: string, win: Window | null) => void;
  /** Hears the page's ready. */
  readonly onReady?: (from: string, win: Window | null) => void;
  /** A page's document loaded; `shownBefore` is the page that showed until now. Runs before a latest page takes over. */
  readonly onPageLoad?: (page: string, win: Window | null, shownBefore: string | null) => void;
  /** A page took over as the one on show (the first load, a reload's swap). */
  readonly onLoad?: () => void;
  /** Called with the `src` of a page that loaded without saying it was ready. */
  readonly onFailed: (failed: string) => void;
}) {
  // A document can announce readiness before its iframe's load event.
  const earlyReady = useRef(new WeakSet<HTMLIFrameElement>());
  const timer = useRef<Timer>(null);
  const live = livePages(shown, src);
  useLayoutEffect(() => {
    frame.current = shown === null ? null : (pages.current.get(shown) ?? null);
  }, [frame, pages, shown]);
  useEffect(() => () => stopTimer(timer), []);
  useEffect(() => {
    const listen = (event: MessageEvent): void => {
      for (const from of livePages(shown, src)) {
        const element = pages.current.get(from);
        if (element === undefined) {
          continue;
        }
        const win = element.contentWindow;
        const message = read(event, win, from);
        if (message === null) {
          continue;
        }
        if (isReady(message)) {
          if (timer.current?.src === from) {
            stopTimer(timer);
          } else {
            earlyReady.current.add(element);
          }
          onReady?.(from, win);
          return;
        }
        const key = keyOf(message);
        if (key === null) {
          onMessage(message, from, win);
        } else {
          element.dispatchEvent(
            new KeyboardEvent("keydown", { ...key, bubbles: true, cancelable: true }),
          );
        }
        return;
      }
    };
    window.addEventListener("message", listen);
    return () => window.removeEventListener("message", listen);
  }, [shown, src, pages, read, isReady, keyOf, onMessage, onReady]);
  const loaded = (page: string): void => {
    const element = pages.current.get(page);
    const alreadyReady = element !== undefined && earlyReady.current.delete(element);
    onPageLoad?.(page, element?.contentWindow ?? null, shown);
    if (page !== src) {
      return;
    }
    onShown(page);
    onLoad?.();
    stopTimer(timer);
    if (!alreadyReady) {
      timer.current = { id: window.setTimeout(() => onFailed(page), READY_MS), src: page };
    }
  };
  return (
    <div className="relative min-h-0 w-full flex-1 bg-card">
      {shown === null ? loading : null}
      {live.map((page) => (
        <iframe
          {...attributes}
          aria-hidden={page === shown ? undefined : true}
          className={cn(
            "absolute inset-0 size-full border-0 bg-card",
            page === shown ? null : "invisible",
          )}
          inert={page !== shown}
          key={page}
          onLoad={() => loaded(page)}
          ref={(element) => {
            if (element === null) {
              pages.current.delete(page);
            } else {
              pages.current.set(page, element);
            }
          }}
          referrerPolicy="no-referrer"
          sandbox={sandbox}
          src={page}
          title={title}
        />
      ))}
    </div>
  );
}
