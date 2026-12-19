import {
  CITE_ELEMENT,
  isAppShortcut,
  KEY,
  READ_ONLY,
  READY,
  SCHEME,
  type Scheme,
} from "@overlord/core/artifacts/kit/messages";
import {
  ANNOTATION_MODE,
  DOCUMENT_META,
  type FrameMessage,
  frameToken,
  postToFrame,
  RESTORE_SCROLL,
  REVEAL_ELEMENT,
  readFrameMessage,
  SCROLL,
  SET_ANNOTATION_MODE,
} from "@overlord/core/artifacts/lavishProtocol";
import { consumeReveal, type Reveal } from "@overlord/core/artifacts/reveal";
import { type RefObject, useCallback, useEffect, useRef, useState } from "react";
import { type FrameKey, SandboxFrame } from "@/components/atoms/SandboxFrame";

/** The frame's sandbox (spec D5): scripts, forms, popups and downloads; never `allow-same-origin`. */
const SANDBOX =
  "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";

/** Asks the page to show `reveal`'s element, and takes the request off: one request, one showing. */
function show(win: Window | null, reveal: Reveal | null): void {
  if (reveal === null) {
    return;
  }
  postToFrame(win, { selector: reveal.selector, type: REVEAL_ELEMENT });
  consumeReveal(reveal.seq);
}

const readPage = (event: MessageEvent, win: Window | null, page: string) =>
  readFrameMessage(event, win, frameToken(page));
const isReady = (message: FrameMessage) => message.type === READY;
const keyOf = (message: FrameMessage): FrameKey | null =>
  message.type === KEY && isAppShortcut(message) ? message : null;

/**
 * The artifact's page in a sandboxed frame (`SandboxFrame`): an opaque origin, so it reads nothing of the app. Once a
 * page is on show the viewer tells it the scheme and whether Cite element is on, and switches lavish's own annotation
 * card off (again when the SDK announces itself). A cited part to `reveal` is shown once a page is on show. A new
 * `src` loads beside the page on show and takes over scrolled where the user had it; `onLoad` hears each page that
 * takes over, and `onFailed` a page that never says `overlord:ready`. `onMessage` hears the page's own messages that
 * pass `readFrameMessage`'s checks. `readOnly` tells the bridge the page takes no input in its forms; the frame is
 * never inert for it, since an inert frame takes no wheel, key or touch and so never scrolls.
 */
export function ArtifactFrameView({
  frame,
  src,
  title,
  scheme,
  readOnly,
  citing,
  artifactId,
  reveal,
  onMessage,
  onFailed,
  onLoad,
}: {
  /** Points at the frame on show; null until the first page has loaded. */
  readonly frame: RefObject<HTMLIFrameElement | null>;
  readonly src: string;
  readonly title: string;
  readonly scheme: Scheme;
  /** The review is over: the page scrolls and selects, its forms take no input. */
  readonly readOnly: boolean;
  /** Cite element is on: the bridge outlines the hovered element and reports a click on it. */
  readonly citing: boolean;
  /** Names the frame (`data-artifact-id`), so a note Agentation takes on the frame says which artifact. */
  readonly artifactId?: string;
  /** A cited part to show, once a page is on show; the request is taken off when shown. */
  readonly reveal: Reveal | null;
  /** Stable across renders (a `useCallback`): the listener is set again when it changes. `from` is the page's `src`. */
  readonly onMessage: (message: FrameMessage, from: string) => void;
  /** Stable across renders; called with the `src` of a page that loaded without the bridge. */
  readonly onFailed: (failed: string) => void;
  /** Stable across renders; called when a page takes over as the one on show (the first load, a reload's swap). */
  readonly onLoad: () => void;
}) {
  /** The `src` of the page on show: loaded, the latest or the one before it. */
  const [shown, setShown] = useState<string | null>(null);
  const pages = useRef(new Map<string, HTMLIFrameElement>());
  const scroll = useRef({ x: 0, y: 0 });
  const onPage = useCallback(
    (message: FrameMessage, from: string) => {
      if (message.type === ANNOTATION_MODE) {
        if (message.enabled) {
          postToFrame(pages.current.get(from)?.contentWindow ?? null, {
            enabled: false,
            type: SET_ANNOTATION_MODE,
          });
        }
      } else if (message.type === SCROLL) {
        if (from === shown) {
          scroll.current = { x: message.x, y: message.y };
          onMessage(message, from);
        }
      } else if (message.type === DOCUMENT_META ? from === src : from === shown) {
        onMessage(message, from);
      }
    },
    [shown, src, onMessage],
  );
  const onPageLoad = useCallback(
    (page: string, win: Window | null, shownBefore: string | null) => {
      postToFrame(win, { scheme, type: SCHEME });
      postToFrame(win, { on: citing, type: CITE_ELEMENT });
      postToFrame(win, { on: readOnly, type: READ_ONLY });
      postToFrame(win, { enabled: false, type: SET_ANNOTATION_MODE });
      if (page === src && shownBefore !== null && shownBefore !== page) {
        postToFrame(win, { ...scroll.current, type: RESTORE_SCROLL });
      }
    },
    [citing, readOnly, scheme, src],
  );
  useEffect(() => {
    for (const element of pages.current.values()) {
      postToFrame(element.contentWindow, { scheme, type: SCHEME });
    }
  }, [scheme]);
  useEffect(() => {
    for (const element of pages.current.values()) {
      postToFrame(element.contentWindow, { on: citing, type: CITE_ELEMENT });
    }
  }, [citing]);
  useEffect(() => {
    for (const element of pages.current.values()) {
      postToFrame(element.contentWindow, { on: readOnly, type: READ_ONLY });
    }
  }, [readOnly]);
  useEffect(() => {
    if (shown !== null) {
      show(frame.current?.contentWindow ?? null, reveal);
    }
  }, [frame, shown, reveal]);
  return (
    <SandboxFrame<FrameMessage>
      attributes={artifactId === undefined ? undefined : { "data-artifact-id": artifactId }}
      frame={frame}
      isReady={isReady}
      keyOf={keyOf}
      loading={
        <p
          className="absolute inset-0 grid place-items-center text-muted-foreground text-sm"
          role="status"
        >
          Opening the artifact…
        </p>
      }
      onFailed={onFailed}
      onLoad={onLoad}
      onMessage={onPage}
      onPageLoad={onPageLoad}
      onShown={setShown}
      pages={pages}
      read={readPage}
      sandbox={SANDBOX}
      shown={shown}
      src={src}
      title={title}
    />
  );
}
