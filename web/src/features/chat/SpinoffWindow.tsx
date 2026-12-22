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
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Textarea } from "@/components/atoms/Textarea";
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
export function kept(box: Box, frame: { readonly width: number; readonly height: number }): Box {
  const w = clamp(box.w, Math.min(MIN_W, frame.width), Math.max(frame.width, 0));
  const h = clamp(box.h, Math.min(MIN_H, frame.height), Math.max(frame.height, 0));
  return {
    h,
    w,
    x: clamp(box.x, 0, Math.max(frame.width - w, 0)),
    y: clamp(box.y, 0, Math.max(frame.height - h, 0)),
  };
}

function resizeBox(
  box: Box,
  dx: number,
  dy: number,
  frame: { readonly width: number; readonly height: number },
): Box {
  const minWidth = Math.min(MIN_W, frame.width);
  const minHeight = Math.min(MIN_H, frame.height);
  // Only the bottom-left corner moves: constrain the size to the room below and left of the fixed edges.
  const right = clamp(box.x + box.w, minWidth, frame.width);
  const y = clamp(box.y, 0, frame.height - minHeight);
  const w = clamp(box.w - dx, minWidth, right);
  const h = clamp(box.h + dy, minHeight, frame.height - y);
  return { h, w, x: right - w, y };
}

function frameSize(frame: RefObject<HTMLDivElement | null>) {
  const at = frame.current?.getBoundingClientRect();
  return { height: at?.height ?? 0, width: at?.width ?? 0 };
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
  const { chat, close, error, ready, retry, send, stop, submitting } = useSpinoff(project, session);
  const [box, setBox] = useState<Box | null>(null);
  const [draft, setDraft] = useState<{ readonly text: string; readonly quoted: Citation | null }>({
    quoted: quote,
    text: "",
  });
  const { text, quoted } = draft;
  const drag = useRef<{
    readonly from: Box;
    readonly px: number;
    readonly py: number;
    readonly resize: boolean;
  } | null>(null);
  const log = useRef<HTMLDivElement>(null);

  const size = () => frameSize(frame);
  useLayoutEffect(() => {
    setBox(openingBox(frameSize(frame)));
  }, [frame]);
  useEffect(() => {
    const el = frame.current;
    if (el === null) {
      return;
    }
    const watch = new ResizeObserver(() =>
      setBox((b) => (b === null ? b : kept(b, frameSize(frame)))),
    );
    watch.observe(el);
    return () => watch.disconnect();
  }, [frame]);
  useEffect(() => {
    // Follows the reply: runs on every change of the conversation.
    void chat;
    const el = log.current;
    if (el !== null) {
      el.scrollTop = el.scrollHeight;
    }
  }, [chat]);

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
    const bounds = size();
    setBox(
      d.resize
        ? resizeBox(d.from, dx, dy, bounds)
        : kept({ ...d.from, x: d.from.x + dx, y: d.from.y + dy }, bounds),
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
    const bounds = size();
    setBox(
      resize
        ? resizeBox(box, dx, dy, bounds)
        : kept({ ...box, x: box.x + dx, y: box.y + dy }, bounds),
    );
  };

  const submit = async () => {
    const words = text.trim();
    if (words === "" || !ready || chat.busy || submitting) {
      return;
    }
    const message = quoted === null ? words : formatCited([quoted], words);
    const cleared = { quoted: null, text: "" };
    setDraft(cleared);
    if (!(await send(message))) {
      setDraft((current) => (current === cleared ? draft : current));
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
          <Button
            aria-label="Move the spin-off (arrow keys)"
            className="flex min-w-0 flex-1 cursor-grab touch-none items-center gap-2 rounded-sm py-1 text-left text-sm active:cursor-grabbing"
            variant="bare"
            onKeyDown={arrows(false)}
            onPointerCancel={end}
            onPointerDown={begin(false)}
            onPointerMove={move}
            onPointerUp={end}
          >
            <GripHorizontalIcon
              aria-hidden="true"
              className="size-4 shrink-0 text-muted-foreground"
            />
            <span className="font-medium whitespace-nowrap">Spin-off</span>
            <span className="truncate text-muted-foreground text-xs">
              a copy of this session, discarded on close
            </span>
          </Button>
          <Button
            aria-label="Close the spin-off and discard it"
            onClick={() => {
              void close();
              onClose();
            }}
            size="inline"
            iconOnly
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
          {error === null || ready ? null : (
            <ErrorLine>
              {error}{" "}
              <Button className="underline" onClick={retry} variant="bare">
                Try again
              </Button>
            </ErrorLine>
          )}
        </div>
        <div className="flex min-h-0 flex-col gap-1.5 border-t px-3 py-2">
          {error !== null && ready ? (
            <ErrorLine className="max-h-12 shrink-0 overflow-y-auto wrap-anywhere" size="xs">
              {error}
            </ErrorLine>
          ) : null}
          {quoted === null ? null : (
            <div className="overflow-y-auto">
              <Cited
                citation={quoted}
                remove={() => setDraft((now) => ({ ...now, quoted: null }))}
              />
            </div>
          )}
          <div className="flex shrink-0 items-end gap-1.5">
            <Textarea
              aria-label="Message to the spin-off"
              autoFocus
              className="max-h-32 min-h-0 flex-1 resize-none px-2.5 py-1.5 text-sm"
              disabled={!ready}
              onChange={(event) => {
                const text = event.target.value;
                setDraft((now) => ({ ...now, text }));
              }}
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
              <Button aria-label="Stop the spin-off" onClick={stop} size="dense" variant="outline">
                <SquareIcon />
                Stop
              </Button>
            ) : (
              <Button
                disabled={!ready || submitting || text.trim() === ""}
                onClick={() => void submit()}
                size="dense"
              >
                Send
              </Button>
            )}
          </div>
        </div>
        <Button
          aria-label="Resize the spin-off (arrow keys)"
          className="absolute bottom-0 left-0 size-4 cursor-nesw-resize touch-none rounded-tr-sm"
          variant="bare"
          onKeyDown={arrows(true)}
          onPointerCancel={end}
          onPointerDown={begin(true)}
          onPointerMove={move}
          onPointerUp={end}
        />
      </section>
    </div>
  );
}
