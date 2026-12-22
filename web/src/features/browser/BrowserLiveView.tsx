/**
 * A server-browser tab's body: the page of one tab of the server's Chrome, streamed as JPEG frames over its live
 * WebSocket (`GET /api/browser/tabs/{id}/live`). "Take over" holds the tab for the user: its owning session's commands
 * wait, and the mouse, wheel, keys and paste over the picture go to the page. "Hand back" (or closing the tab) lets the
 * session go on. A dropped socket or a tab that is gone says so, with Reconnect to open the socket again.
 */

import { type BrowserTab, browserLiveSocketPath } from "@overlord/api/browser/browser";
import {
  buttonOf,
  dialogFrame,
  type Frame,
  frameOf,
  heldButtonOf,
  isPasteShortcut,
  type KeyInput,
  keyFrame,
  modifiersOf,
  mouseFrame,
  pagePoint,
  parseLive,
  RELEASE,
  STOP,
  TAKE,
  textFrame,
  wheelFrame,
  wheelPixels,
} from "@overlord/core/browser/live";
import { socketUrl } from "@overlord/core/terminal/socket";
import { GlobeIcon } from "lucide-react";
import {
  type ClipboardEvent,
  createContext,
  type KeyboardEvent,
  type MouseEvent,
  type Ref,
  type RefObject,
  useCallback,
  useContext,
  useEffect,
  useEffectEvent,
  useId,
  useRef,
  useState,
} from "react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { useDockBrowsersOrNull } from "@/features/dock/DockProvider";
import { webPlatform } from "@/platform";

/** Where the stream stands: opening, streaming, the socket dropped, or the tab ended (with the server's reason). */
type Link =
  | { readonly kind: "connecting" }
  | { readonly kind: "live" }
  | { readonly kind: "closed" }
  | { readonly kind: "gone"; readonly reason: string };

type LiveSocket = Pick<WebSocket, "addEventListener" | "close" | "readyState" | "send">;

/** A socket factory scoped to this view's tree, so fixtures can run alongside real or other scripted views. */
export const BrowserLiveSocket = createContext<(url: string) => LiveSocket>(
  (url) => new WebSocket(url),
);

/** The tab `id`; Reconnect remounts the screen, which opens the socket again. */
export function BrowserLiveView({ id }: { readonly id: string }) {
  const [attempt, setAttempt] = useState(0);
  return <BrowserScreen id={id} key={attempt} onReconnect={() => setAttempt((n) => n + 1)} />;
}

const PAGE_KEYS = [
  { key: "Tab", keyCode: 9, label: "Tab", shiftKey: false },
  { key: "Tab", keyCode: 9, label: "Shift+Tab", shiftKey: true },
  { key: "Escape", keyCode: 27, label: "Escape", shiftKey: false },
] as const;

function keyInputOf(event: KeyboardEvent<HTMLElement>): KeyInput {
  return {
    altKey: event.altKey,
    code: event.code,
    ctrlKey: event.ctrlKey,
    key: event.key,
    keyCode: event.keyCode,
    metaKey: event.metaKey,
    shiftKey: event.shiftKey,
  };
}

function usePageKeyboard(
  held: boolean,
  send: (frame: string) => void,
  toggle: RefObject<HTMLButtonElement | null>,
) {
  const forwardedKeys = useRef<Map<string, KeyInput> | null>(null);
  useEffect(() => {
    if (!held) {
      forwardedKeys.current?.clear();
    }
  }, [held]);

  const onKey = (down: boolean, event: KeyboardEvent<HTMLElement>) => {
    // Keep normal focus navigation local and let Escape return directly to Hand back.
    if (!held || event.nativeEvent.isComposing || event.key === "Tab") {
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      if (down) {
        toggle.current?.focus();
      }
      return;
    }
    const input = keyInputOf(event);
    const code = input.code || input.key;
    if (down) {
      // Leave paste to the browser on keydown; keyup still belongs to any earlier forwarded press.
      if (isPasteShortcut(input)) {
        return;
      }
      forwardedKeys.current ??= new Map();
      forwardedKeys.current.set(code, input);
    } else if (!forwardedKeys.current?.delete(code)) {
      // A local control can focus the page before the key that activated it is released.
      return;
    }
    event.preventDefault();
    send(keyFrame(down ? "down" : "up", input));
  };
  const onSurfaceBlur = () => {
    const keys = forwardedKeys.current;
    if (!held || keys === null) {
      return;
    }
    // Local navigation changes the target of keyup. Release only keys the page saw go down.
    for (const input of keys.values()) {
      send(
        keyFrame("up", {
          ...input,
          altKey: false,
          ctrlKey: false,
          metaKey: false,
          shiftKey: false,
        }),
      );
    }
    keys.clear();
  };
  const onPaste = (event: ClipboardEvent<HTMLElement>) => {
    if (!held) {
      return;
    }
    event.preventDefault();
    const text = event.clipboardData.getData("text/plain");
    if (text !== "") {
      send(textFrame(text));
    }
  };

  return { onKey, onPaste, onSurfaceBlur };
}

function PageKeyControls({
  controlsRef,
  send,
}: {
  readonly controlsRef: Ref<HTMLFieldSetElement>;
  readonly send: (frame: string) => void;
}) {
  return (
    <fieldset className="min-w-0 shrink-0 border-t border-border" ref={controlsRef}>
      <legend className="sr-only">Send keys to the page</legend>
      <div className="flex flex-wrap items-center gap-2 px-4 py-2">
        <span aria-hidden="true" className="text-xs text-muted-foreground">
          Send to page:
        </span>
        {PAGE_KEYS.map(({ key, keyCode, label, shiftKey }) => (
          <Button
            aria-label={`Send ${label} to the page`}
            key={label}
            onClick={() => {
              const input = {
                altKey: false,
                code: key,
                ctrlKey: false,
                key,
                keyCode,
                metaKey: false,
                shiftKey,
              };
              send(keyFrame("down", input));
              send(keyFrame("up", input));
            }}
            size="dense"
            type="button"
            variant="outline"
          >
            {label}
          </Button>
        ))}
      </div>
    </fieldset>
  );
}

/** Where `event` is on the page the picture shows, in the page's CSS pixels; null before the first frame. */
function pointOf(
  img: HTMLImageElement | null,
  page: Frame | null,
  event: { readonly clientX: number; readonly clientY: number },
) {
  if (img === null || page === null) {
    return null;
  }
  const rect = img.getBoundingClientRect();
  return pagePoint(
    { height: rect.height, left: rect.left, top: rect.top, width: rect.width },
    page,
    { x: event.clientX, y: event.clientY },
  );
}

function sendOn(socket: LiveSocket | null, text: string) {
  if (socket?.readyState === WebSocket.OPEN) {
    socket.send(text);
  }
}

/** The tab's title, address and driver, and the button that takes the tab over or hands it back. */
function LiveHeader({
  tab,
  held,
  ended,
  onToggle,
  onStop,
  toggleRef,
}: {
  readonly tab: BrowserTab | null;
  readonly held: boolean;
  readonly ended: boolean;
  readonly onToggle: () => void;
  readonly onStop: () => void;
  readonly toggleRef: Ref<HTMLButtonElement>;
}) {
  const owner = tab?.owner ?? null;
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-border px-4 py-2">
      <div className="flex min-w-0 flex-1 basis-32 flex-col gap-0.5">
        <span className="truncate text-sm font-medium">
          {tab === null || tab.title === "" ? "Browser tab" : tab.title}
        </span>
        <span className="truncate font-mono text-xs text-muted-foreground">{tab?.url ?? ""}</span>
        <span className="text-xs text-muted-foreground">
          {tab === null ? "Connecting…" : owner === null ? "Opened by you" : `Driven by ${owner}`}
        </span>
      </div>
      {held ? <Badge variant="warn">Held by you</Badge> : null}
      <Button
        disabled={tab === null || ended}
        onClick={onStop}
        size="dense"
        title="Ends the script the page is running, for a page that stopped answering"
        variant="outline"
      >
        Stop page script
      </Button>
      <Button
        disabled={tab === null || ended}
        onClick={onToggle}
        ref={toggleRef}
        size="dense"
        variant={held ? "default" : "outline"}
      >
        {held ? "Hand back" : "Take over"}
      </Button>
    </div>
  );
}

function LiveDialog({
  dialog,
  onAnswer,
}: {
  readonly dialog: NonNullable<BrowserTab["dialog"]>;
  readonly onAnswer: (frame: string) => void;
}) {
  const prompt = dialog.kind === "prompt";
  const response = useRef<HTMLInputElement>(null);
  const responseId = useId();
  return (
    <form
      className="flex shrink-0 flex-wrap items-center gap-3 border-b border-border bg-warn/10 px-4 py-2 text-sm"
      onSubmit={(event) => {
        event.preventDefault();
        onAnswer(dialogFrame(true, response.current?.value));
      }}
    >
      <span className="min-w-0 flex-1 wrap-anywhere" role="alert">
        The page is waiting on{" "}
        {dialog.kind === "beforeunload" ? "a leave-page prompt" : `a ${dialog.kind}`}
        {dialog.message === "" ? "" : `: ${dialog.message}`}
      </span>
      {prompt ? (
        <label className="flex basis-full flex-col gap-1" htmlFor={responseId}>
          Prompt response
          <Input
            defaultValue={dialog.defaultPrompt}
            id={responseId}
            key={JSON.stringify([dialog.message, dialog.defaultPrompt])}
            ref={response}
            type="text"
          />
        </label>
      ) : null}
      {dialog.kind === "alert" ? null : (
        <Button
          className={prompt ? "ms-auto" : undefined}
          onClick={() => onAnswer(dialogFrame(false))}
          size="dense"
          type="button"
          variant="outline"
        >
          Cancel
        </Button>
      )}
      <Button size="dense" type="submit">
        {prompt || dialog.kind === "confirm" || dialog.kind === "beforeunload" ? "OK" : "Dismiss"}
      </Button>
    </form>
  );
}

/**
 * The tab's live socket, open while `id` is shown: its stream state, the tab's state, the last frame (also kept in
 * `page` for the handlers that scale a pointer onto the page) and the socket itself, which `send` writes to.
 */
function useBrowserLiveSocket(id: string) {
  const connect = useContext(BrowserLiveSocket);
  const dock = useDockBrowsersOrNull();
  const [link, setLink] = useState<Link>({ kind: "connecting" });
  const [tab, setTab] = useState<BrowserTab | null>(null);
  const [frame, setFrame] = useState<Frame | null>(null);
  const socket = useRef<LiveSocket | null>(null);
  const page = useRef<Frame | null>(null);
  const syncTitle = useEffectEvent((title: string) => dock?.sync(id, title));

  useEffect(() => {
    let disposed = false;
    const ws = connect(
      socketUrl(webPlatform.baseUrl, window.location.href, browserLiveSocketPath(id)),
    );
    socket.current = ws;
    ws.addEventListener("open", () => setLink({ kind: "live" }));
    ws.addEventListener("message", (event) => {
      const message = typeof event.data === "string" ? parseLive(event.data) : null;
      if (message === null || disposed) {
        return;
      }
      if (message.type === "frame") {
        const next = frameOf(message);
        page.current = next;
        setFrame(next);
      } else if (message.type === "state") {
        setTab({
          ...message.tab,
          dialog: message.tab.dialog ?? null,
          owner: message.tab.owner ?? null,
        });
        syncTitle(message.tab.title);
      } else {
        setLink({ kind: "gone", reason: message.reason });
      }
    });
    ws.addEventListener("close", () => {
      if (!disposed) {
        // A `gone` message already said why; a bare close is a dropped socket.
        setLink((was) => (was.kind === "gone" ? was : { kind: "closed" }));
      }
    });
    return () => {
      disposed = true;
      // Closing the socket hands the tab back.
      ws.close();
      socket.current = null;
    };
  }, [connect, id]);

  return { frame, link, page, socket, tab };
}

function BrowserScreen({
  id,
  onReconnect,
}: {
  readonly id: string;
  readonly onReconnect: () => void;
}) {
  const { frame, link, page, socket, tab } = useBrowserLiveSocket(id);
  const picture = useRef<HTMLImageElement | null>(null);
  const surface = useRef<HTMLDivElement | null>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const reconnect = useRef<HTMLButtonElement>(null);
  const displacedPageKeyFocus = useRef(false);
  const pageKeyControlsRef = useCallback((group: HTMLFieldSetElement | null) => {
    if (group === null) {
      return;
    }
    return () => {
      // Capture focus before the controls are removed and the browser resets it to the body.
      displacedPageKeyFocus.current = group.contains(group.ownerDocument.activeElement);
    };
  }, []);
  const keyboardHelp = useId();
  const pressed = useRef<{ button: "left" | "middle" | "right"; x: number; y: number } | null>(
    null,
  );
  const ended = link.kind === "gone" || link.kind === "closed";
  const held = link.kind === "live" && tab?.held === true;
  // After "Take over" the keys go to the page: the picture takes the focus once the server says it is held.
  const focusOnHold = useRef(false);
  // Answering the page's dialog or stopping its script is the user acting on the tab: it takes the tab over first.
  const actOnPage = (frame: string) => {
    if (!held) {
      focusOnHold.current = true;
      send(TAKE);
    }
    send(frame);
  };

  const send = (text: string) => sendOn(socket.current, text);
  const { onKey, onPaste, onSurfaceBlur } = usePageKeyboard(held, send, toggle);
  const onWheel = useEffectEvent((event: WheelEvent) => {
    if (!held) {
      return;
    }
    const at = pointOf(picture.current, page.current, event);
    if (at === null) {
      return;
    }
    event.preventDefault();
    const unit = picture.current?.getBoundingClientRect().height ?? 0;
    sendOn(
      socket.current,
      wheelFrame(
        at,
        wheelPixels(event.deltaX, event.deltaMode, unit),
        wheelPixels(event.deltaY, event.deltaMode, unit),
        modifiersOf(event),
      ),
    );
  });
  // The wheel scrolls the page, not the dock: React's own wheel listener is passive and cannot stop the scroll.
  useEffect(() => {
    const el = surface.current;
    if (el === null) {
      return;
    }
    const listener = (event: WheelEvent) => onWheel(event);
    el.addEventListener("wheel", listener, { passive: false });
    return () => el.removeEventListener("wheel", listener);
  }, []);
  useEffect(() => {
    if (ended) {
      focusOnHold.current = false;
      if (
        surface.current === document.activeElement ||
        (displacedPageKeyFocus.current && document.activeElement === document.body)
      ) {
        reconnect.current?.focus();
      }
    }
    displacedPageKeyFocus.current = false;
    if (!held) {
      pressed.current = null;
    } else if (focusOnHold.current) {
      focusOnHold.current = false;
      surface.current?.focus();
    }
  }, [ended, held]);

  const onMouse = (kind: "mousePressed" | "mouseReleased" | "mouseMoved", event: MouseEvent) => {
    if (!held) {
      return;
    }
    const at = pointOf(picture.current, page.current, event);
    if (at === null) {
      return;
    }
    if (kind === "mouseMoved") {
      if (pressed.current !== null) {
        pressed.current = { ...pressed.current, ...at };
      }
      send(
        mouseFrame({
          event: kind,
          at,
          button: heldButtonOf(event.buttons),
          clickCount: 0,
          modifiers: modifiersOf(event),
        }),
      );
      return;
    }
    const button = buttonOf(event.button);
    if (kind === "mousePressed") {
      surface.current?.focus();
      pressed.current = { button, ...at };
    } else {
      pressed.current = null;
    }
    send(
      mouseFrame({
        event: kind,
        at,
        button,
        clickCount: Math.max(1, event.detail),
        modifiers: modifiersOf(event),
      }),
    );
  };
  // A press dragged off the picture ends there: the page never sees a button stuck down.
  const onLeave = (event: MouseEvent) => {
    const down = pressed.current;
    if (held && down !== null) {
      pressed.current = null;
      send(
        mouseFrame({
          event: "mouseReleased",
          at: down,
          button: down.button,
          clickCount: 1,
          modifiers: modifiersOf(event),
        }),
      );
    }
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col bg-card">
      <LiveHeader
        ended={ended}
        held={held}
        onStop={() => actOnPage(STOP)}
        onToggle={() => {
          focusOnHold.current = !held;
          send(held ? RELEASE : TAKE);
        }}
        tab={tab}
        toggleRef={toggle}
      />
      {held ? (
        <p
          className="shrink-0 border-b border-border px-4 py-1 text-xs text-muted-foreground"
          id={keyboardHelp}
        >
          Tab and Shift+Tab move focus locally. Escape focuses Hand back.
        </p>
      ) : null}
      {tab?.dialog != null && !ended ? (
        <LiveDialog
          dialog={tab.dialog}
          onAnswer={(frame) => {
            actOnPage(frame);
            if (held) {
              // Restore focus now: a later socket update must not pull the user back from another control.
              surface.current?.focus({ preventScroll: true });
            }
          }}
        />
      ) : null}
      <div className="flex min-h-0 flex-1 flex-col overflow-auto bg-muted">
        <div
          aria-describedby={held ? keyboardHelp : undefined}
          aria-label={
            held ? "Browser page, held by you: keys and mouse go to the page" : "Browser page"
          }
          className="relative flex flex-1 shrink-0 flex-col outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset"
          onBlur={onSurfaceBlur}
          onContextMenu={(event) => held && event.preventDefault()}
          onKeyDown={(event) => onKey(true, event)}
          onKeyUp={(event) => onKey(false, event)}
          onMouseDown={(event) => onMouse("mousePressed", event)}
          onMouseLeave={onLeave}
          onMouseMove={(event) => onMouse("mouseMoved", event)}
          onMouseUp={(event) => onMouse("mouseReleased", event)}
          onPaste={onPaste}
          ref={surface}
          role="application"
          tabIndex={held ? 0 : -1}
        >
          {frame === null ? (
            <div className="flex flex-1 items-center justify-center text-muted-foreground">
              <GlobeIcon aria-hidden="true" className="size-6" />
            </div>
          ) : (
            <img
              alt={tab?.title ?? "Browser tab"}
              className="block w-full select-none"
              draggable={false}
              ref={picture}
              src={frame.src}
            />
          )}
        </div>
      </div>
      {held ? <PageKeyControls controlsRef={pageKeyControlsRef} send={send} /> : null}
      {link.kind === "live" || link.kind === "connecting" ? null : (
        <div
          className="flex shrink-0 items-center gap-3 border-t border-border px-4 py-2 text-sm text-muted-foreground"
          role="status"
        >
          <span className="min-w-0 flex-1">
            {link.kind === "gone" ? `This tab is gone: ${link.reason}` : "The stream was closed."}
          </span>
          <Button onClick={onReconnect} ref={reconnect} size="dense" variant="outline">
            Reconnect
          </Button>
        </div>
      )}
    </div>
  );
}
