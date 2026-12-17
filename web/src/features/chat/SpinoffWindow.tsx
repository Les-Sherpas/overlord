import { type Citation, formatCited } from "@overlord/core/chat/cite";
import { drawnRows } from "@overlord/core/chat/fold";
import { useSpinoff } from "@overlord/core/chat/useSpinoff";
import { cn } from "cn";
import { GripHorizontalIcon, SquareIcon, XIcon } from "lucide-react";
import {
  type KeyboardEvent,
  type PointerEvent,
  type RefObject,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { clamp } from "@/lib/clamp";
import { Cited } from "./Cited";
import { Message } from "./Message";
import { CHAT_TEXT } from "./text";

/** The window's box in its frame's own coordinates, px. */
type Box = { readonly x: number; readonly y: number; readonly w: number; readonly h: number };

const MARGIN = 12;
const MIN_W = 260;
const MIN_H = 220;
const STEP = 16;

/**
 * Where the window opens: against the frame's right edge and head, narrower than 40% of the frame (never less than
 * MIN_W), so the thread's centre stays uncovered where the frame allows it.
 */
export function openingBox(frame: { readonly width: number; readonly height: number }): Box {
  const w = Math.min(frame.width - 2 * MARGIN, Math.max(MIN_W, Math.min(380, frame.width * 0.4)));
  const h = Math.min(frame.height - 2 * MARGIN, Math.max(MIN_H, Math.min(480, frame.height * 0.7)));
  return { h, w, x: frame.width - w - MARGIN, y: MARGIN };
}

/** `box` held inside the frame: the window never leaves the thread's area, so it never reaches the composer below it. */
export function kept(
  box: Box,
  frame: { readonly width: number; readonly height: number },
): Box {
  const w = clamp(box.w, Math.min(MIN_W, frame.width), Math.max(frame.width, 0));
  const h = clamp(box.h, Math.min(MIN_H, frame.height), Math.max(frame.height, 0));
  return {
    h,
    w,
    x: clamp(box.x, 0, Math.max(frame.width - w, 0)),
    y: clamp(box.y, 0, Math.max(frame.height - h, 0)),
  };
}

/**
 * A spin-off: a small chat with a copy of the session, floating over the thread's frame. It is ephemeral: the copy opens
 * when the window does and is destroyed, with everything said in it, when Close is pressed or the window goes. Nothing
 * said here reaches the session. The window moves by its head and resizes by its corner, held inside `frame`, which ends
 * above the composer.
 */
export function SpinoffWindow({
  frame,
  onClose,
  project,
  quote,
  session,
}: {
  readonly frame: RefObject<HTMLDivElement | null>;
  readonly onClose: () => void;
  readonly project: string;
  /** The selection the spin-off opened on: the first quote of its first message. */
  readonly quote: Citation;
  readonly session: string;
}) {
  const { chat, close, error, ready, retry, send, stop } = useSpinoff(project, session);
  const [box, setBox] = useState<Box | null>(null);
  const [text, setText] = useState("");
  const [quoted, setQuoted] = useState<Citation | null>(quote);
  const drag = useRef<{
    readonly from: Box;
    readonly px: number;
    readonly py: number;
    readonly resize: boolean;
  } | null>(null);
  const log = useRef<HTMLDivElement>(null);

  const size = () => {
    const at = frame.current?.getBoundingClientRect();
    return { height: at?.height ?? 0, width: at?.width ?? 0 };
  };
  useLayoutEffect(() => {
    setBox(openingBox(size()));
    // The frame's size at the first paint is all the opening box reads.
    // biome-ignore lint/correctness/useExhaustiveDependencies: opens once.
  }, []);
  useEffect(() => {
    const el = frame.current;
    if (el === null) {
      return;
    }
    const watch = new ResizeObserver(() => setBox((b) => (b === null ? b : kept(b, size()))));
    watch.observe(el);
    return () => watch.disconnect();
    // biome-ignore lint/correctness/useExhaustiveDependencies: `size` reads the frame ref.
  }, [frame]);
  useEffect(() => {
    const el = log.current;
    if (el !== null) {
      el.scrollTop = el.scrollHeight;
    }
  }, [chat.entries, chat.live, chat.tools]);

  if (box === null) {
    return null;
  }
  const begin = (resize: boolean) => (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) {
      return;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { from: box, px: event.clientX, py: event.clientY, resize };
  };
  const move = (event: PointerEvent<HTMLElement>) => {
    const d = drag.current;
    if (d === null) {
      return;
    }
    const dx = event.clientX - d.px;
    const dy = event.clientY - d.py;
    // The resize handle is the bottom-left corner: the window is anchored by its right edge and head.
    setBox(
      kept(
        d.resize
          ? { ...d.from, h: d.from.h + dy, w: d.from.w - dx, x: d.from.x + dx }
          : { ...d.from, x: d.from.x + dx, y: d.from.y + dy },
        size(),
      ),
    );
  };
  const end = () => {
    drag.current = null;
  };
  const arrows = (resize: boolean) => (event: KeyboardEvent<HTMLElement>) => {
    const by: Record<string, readonly [number, number]> = {
      ArrowDown: [0, STEP],
      ArrowLeft: [-STEP, 0],
      ArrowRight: [STEP, 0],
      ArrowUp: [0, -STEP],
    };
    const [dx, dy] = by[event.key] ?? [0, 0];
    if (dx === 0 && dy === 0) {
      return;
    }
    event.preventDefault();
    setBox(
      kept(
        resize
          ? { ...box, h: box.h + dy, w: box.w - dx, x: box.x + dx }
          : { ...box, x: box.x + dx, y: box.y + dy },
        size(),
      ),
    );
  };

  const submit = async () => {
    const words = text.trim();
    if (words === "" || !ready || chat.busy) {
      return;
    }
    const message = quoted === null ? words : formatCited([quoted], words);
    setText("");
    setQuoted(null);
    if (!(await send(message))) {
      setText(words);
      setQuoted(quoted);
    }
  };
  const rows = drawnRows(chat);

  return (
    <div className="pointer-events-none absolute inset-0 z-pane-popover overflow-hidden">
      <section
        aria-label="Spin-off"
        className="pointer-events-auto absolute flex min-h-0 flex-col overflow-hidden rounded-lg border bg-popover text-popover-foreground shadow-lg"
        data-spinoff=""
        style={{ height: box.h, left: box.x, top: box.y, width: box.w }}
      >
        <header className="flex items-center gap-1 border-b bg-card px-2 py-1">
          <button
            aria-label="Move the spin-off (arrow keys)"
            className="flex min-w-0 flex-1 cursor-grab touch-none items-center gap-2 rounded-sm py-1 text-left text-sm outline-none focus-visible:ring-3 focus-visible:ring-ring/50 active:cursor-grabbing"
            onKeyDown={arrows(false)}
            onPointerCancel={end}
            onPointerDown={begin(false)}
            onPointerMove={move}
            onPointerUp={end}
            type="button"
          >
            <GripHorizontalIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
            <span className="font-medium">Spin-off</span>
            <span className="truncate text-muted-foreground text-xs">
              a copy of this session, discarded on close
            </span>
          </button>
          <Button
            aria-label="Close the spin-off and discard it"
            onClick={() => {
              void close().then(onClose);
            }}
            size="icon-xs"
            variant="ghost"
          >
            <XIcon />
          </Button>
        </header>
        <div
          className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto overscroll-contain px-3 py-2"
          aria-live="polite"
          ref={log}
        >
          {rows.length === 0 && error === null ? (
            <p className="text-muted-foreground text-sm">
              {ready
                ? "Ask anything about the excerpt. This copy knows the session up to now and can read the repository; nothing said here reaches the session."
                : "Opening a copy of the session…"}
            </p>
          ) : null}
          {rows.map((row) =>
            row.kind === "message" ? (
              <Message entry={row.entry} key={row.key} session={session} />
            ) : row.kind === "call" ? (
              <p className={cn("truncate text-muted-foreground text-xs", CHAT_TEXT)} key={row.key}>
                {row.line}
              </p>
            ) : null,
          )}
          {error === null ? null : (
            <p className="text-destructive text-sm" role="alert">
              {error}{" "}
              {ready ? null : (
                <button className="underline" onClick={retry} type="button">
                  Try again
                </button>
              )}
            </p>
          )}
        </div>
        <div className="flex flex-col gap-1.5 border-t px-3 py-2">
          {quoted === null ? null : <Cited citation={quoted} remove={() => setQuoted(null)} />}
          <div className="flex items-end gap-1.5">
            <Textarea
              aria-label="Message to the spin-off"
              autoFocus
              className="max-h-32 min-h-0 flex-1 resize-none px-2.5 py-1.5 text-sm"
              disabled={!ready}
              onChange={(event) => setText(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
                  event.preventDefault();
                  void submit();
                }
              }}
              placeholder="Ask the copy…"
              rows={1}
              value={text}
            />
            {chat.busy ? (
              <Button aria-label="Stop the spin-off" onClick={stop} size="sm" variant="outline">
                <SquareIcon />
                Stop
              </Button>
            ) : (
              <Button
                disabled={!ready || text.trim() === ""}
                onClick={() => void submit()}
                size="sm"
              >
                Send
              </Button>
            )}
          </div>
        </div>
        <button
          aria-label="Resize the spin-off (arrow keys)"
          className="absolute bottom-0 left-0 size-4 cursor-nesw-resize touch-none rounded-tr-sm outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
          onKeyDown={arrows(true)}
          onPointerCancel={end}
          onPointerDown={begin(true)}
          onPointerMove={move}
          onPointerUp={end}
          type="button"
        />
      </section>
    </div>
  );
}
