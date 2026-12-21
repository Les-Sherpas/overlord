import { messageOf } from "@overlord/api/errors";
import { parseCited, wordsOf } from "@overlord/core/chat/cite";
import type { Queue } from "@overlord/core/chat/fold";
import { queuedImages, type Sent } from "@overlord/core/chat/outbox";
import { plainTaskRefs } from "@overlord/core/chat/tasks";
import { MOTION_DURATION_S, MOTION_EASE_MOVE, MOTION_FAST_S } from "@overlord/core/tokens/motion";
import { cn } from "cn";
import { ImageIcon, InfoIcon, ListEndIcon, SquareIcon, XIcon } from "lucide-react";
import { AnimatePresence, m } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { AnimatedItem, AnimatedList } from "@/components/atoms/AnimatedList";
import { Button } from "@/components/atoms/Button";
import { sectionHeading } from "@/components/atoms/SectionHeading";
import { Spinner } from "@/components/atoms/Spinner";
import { Tip, Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { ImageStrip, numbered } from "@/components/organisms/ImageThumb";
import { useReducedMotion } from "@/lib/motion";
import { postFailure } from "@/lib/notify";

/** Which of the agent's two queues a message sits in. */
type QueuedKind = keyof Queue;

/** A queued message as one line: its own words (task references as their labels), after how many excerpts it cites. */
function lineOf(text: string): string {
  const n = parseCited(text).citations.length;
  const words = plainTaskRefs(wordsOf(text));
  return n === 0 ? words : `(cites ${n} excerpt${n === 1 ? "" : "s"}) ${words}`;
}

/**
 * The message's first words: what a control that acts on it is named after, since its label cannot carry them all. A
 * message of pictures alone is named after them.
 */
function headOf(text: string, pictures: number): string {
  const words = wordsOf(text)
    .split(/\s+/)
    .filter((word) => word !== "");
  const head = words.slice(0, 8).join(" ");
  if (head === "") {
    if (pictures === 0) {
      return "this message";
    }
    return pictures === 1 ? "an image" : `${pictures} images`;
  }
  return words.length > 8 ? `${head}…` : head;
}

/**
 * Each message's key: its queue, its text and which of the equal messages it is. The agent's queue is plain text, so two
 * equal messages are two places; and a key by position would make the rows below one that left read as the ones that went.
 * A message sent and not yet listed is keyed as it will be once listed, so the row stays one row.
 */
function keysOf(kind: QueuedKind, texts: readonly string[]): readonly string[] {
  const seen = new Map<string, number>();
  return texts.map((text) => {
    const nth = seen.get(text) ?? 0;
    seen.set(text, nth + 1);
    return `${kind}:${nth}:${text}`;
  });
}

/** One message of the queue as a row: its place, when it reaches the turn, its words, and what can be done to it. */
type Row = {
  readonly key: string;
  readonly kind: QueuedKind;
  readonly text: string;
  /** The row's own state: in the agent's queue (`queued`), or sent and not listed yet (`sending`) or refused (`failed`). */
  readonly state: "queued" | "sending" | "failed";
  readonly sent?: Sent;
  /** The pictures it carries, as this page sent them; none known for a message sent elsewhere. */
  readonly images: readonly { readonly data: string; readonly mimeType: string }[];
};

/** When a message of `kind` reaches the session, in full and as the row says it. */
const WHEN: Readonly<Record<QueuedKind, { readonly full: string; readonly short: string }>> = {
  followUp: { full: "sent once this turn ends", short: "after this turn" },
  steering: { full: "into this turn, at its next step", short: "next step" },
};

const ROW_BUTTON = "shrink-0 border-transparent bg-transparent text-muted-foreground";

/**
 * What the agent holds for the running turn, as it reports it: messages steering it at its next step, then messages for
 * after it ends, numbered in the order they reach the session. Any of them can stop the running turn and go now, or
 * leave the queue; the rest keep their order. A message sent and not listed yet shows as sending, or refused with its
 * retry. The list is a live region: a message joining or leaving is announced.
 */
export function Queued({
  deliver,
  dismiss,
  listed,
  queue,
  remove,
  resend,
  unsent,
}: {
  /** Stop the turn and send `message` now. */
  readonly deliver: (message: string, kind: QueuedKind) => Promise<unknown>;
  readonly dismiss: (cid: string) => void;
  /** What this page sent that `queue` lists: the pictures its plain text lacks. */
  readonly listed: readonly Sent[];
  readonly queue: Queue;
  /** Take `message` out of its queue. */
  readonly remove: (message: string, kind: QueuedKind) => Promise<unknown>;
  readonly resend: (cid: string) => void;
  /** What was sent into a queue and is not in `queue` yet. */
  readonly unsent: readonly Sent[];
}) {
  const [pending, setPending] = useState<string | null>(null);
  const still = useReducedMotion();
  const act = (key: string, run: () => Promise<unknown>, failed: string): void => {
    setPending(key);
    void run()
      .catch((thrown: unknown) => postFailure(failed, messageOf(thrown), { area: "Chat" }))
      .finally(() => setPending(null));
  };
  const rows: Row[] = [];
  for (const kind of ["steering", "followUp"] as const) {
    const texts = kind === "steering" ? queue.steering : queue.followUp;
    const sentHere = unsent.filter((one) => one.queue === kind);
    const keys = keysOf(kind, [...texts, ...sentHere.map((one) => one.body.message)]);
    const pictures = queuedImages(listed, kind, texts);
    texts.forEach((text, index) => {
      rows.push({
        images: pictures[index] ?? [],
        key: keys[index] ?? text,
        kind,
        state: "queued",
        text,
      });
    });
    sentHere.forEach((one, index) => {
      rows.push({
        images: one.body.images ?? [],
        key: keys[texts.length + index] ?? one.cid,
        kind,
        sent: one,
        state: one.status === "failed" ? "failed" : "sending",
        text: one.body.message,
      });
    });
  }
  const steering = rows.filter((row) => row.kind === "steering").length;
  // The box grows from nothing with a fade, and leaves faster; for a reader who asked for less motion it only fades.
  const from = still ? { opacity: 0 } : { height: 0, opacity: 0 };
  return (
    <AnimatePresence initial={false}>
      {rows.length === 0 ? null : (
        <m.div
          animate={{ height: "auto", opacity: 1 }}
          className="shrink-0 overflow-clip"
          exit={{ ...from, transition: { duration: MOTION_FAST_S, ease: MOTION_EASE_MOVE } }}
          initial={from}
          key="queued"
          transition={{ duration: MOTION_DURATION_S, ease: MOTION_EASE_MOVE }}
        >
          <section
            aria-label="Queued messages"
            className="mx-auto mb-2 flex w-full max-w-(--measure) min-w-0 flex-col overflow-hidden rounded-md border border-border bg-card"
          >
            <div
              className={cn(
                "flex items-center gap-1.5 border-b border-border-faint px-2.25 py-1.25",
                sectionHeading({ size: "2xs", tracking: "wide" }),
              )}
            >
              <ListEndIcon aria-hidden="true" className="size-3" />
              <span>Queue</span>
              <span className="tabular-nums">{rows.length}</span>
            </div>
            <AnimatedList
              aria-live="polite"
              as="ol"
              aria-label="Queued and steering messages"
              className="flex min-w-0 flex-col"
            >
              {rows.map((row, index) => (
                <AnimatedItem as="li" itemKey={row.key} key={row.key}>
                  <QueueRow
                    dismiss={dismiss}
                    index={index + 1}
                    onDeliver={() =>
                      act(
                        row.key,
                        () => deliver(row.text, row.kind),
                        "Couldn't stop the turn and send it",
                      )
                    }
                    onRemove={() =>
                      act(
                        row.key,
                        () => remove(row.text, row.kind),
                        "Couldn't remove it from the queue",
                      )
                    }
                    pending={pending}
                    resend={resend}
                    row={row}
                  />
                </AnimatedItem>
              ))}
            </AnimatedList>
            {steering === 0 ? null : (
              <p className="flex items-center gap-1.5 border-t border-border-faint px-2.25 py-1.25 text-(length:--text-2xs) text-subtle-foreground">
                <InfoIcon aria-hidden="true" className="size-3 shrink-0" />
                {steering === 1
                  ? "1 of these reaches the turn at its next step"
                  : `${steering} of these reach the turn at its next step`}
              </p>
            )}
          </section>
        </m.div>
      )}
    </AnimatePresence>
  );
}

function QueueRow({
  dismiss,
  index,
  onDeliver,
  onRemove,
  pending,
  resend,
  row,
}: {
  readonly dismiss: (cid: string) => void;
  readonly index: number;
  readonly onDeliver: () => void;
  readonly onRemove: () => void;
  readonly pending: string | null;
  readonly resend: (cid: string) => void;
  readonly row: Row;
}) {
  const busy = pending === row.key;
  const line = lineOf(row.text);
  const head = headOf(row.text, row.images.length);
  const { sent } = row;
  return (
    <div
      className={cn(
        "flex min-h-8 items-center gap-2 border-t border-border-faint px-2 py-0.5 text-(length:--text-sm) pointer-coarse:min-h-11 max-md:flex-wrap",
        index === 1 && "border-t-0",
        row.state === "sending" && "bg-accent/50",
        row.state === "failed" && "bg-destructive-soft text-destructive",
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          "w-4 shrink-0 font-mono text-(length:--text-2xs) font-medium text-subtle-foreground",
          // The danger fill takes its own tone: the muted grey falls under 4.5:1 on it in the dark.
          row.state === "failed" && "text-destructive",
        )}
      >
        {index}
      </span>
      <Tip text={WHEN[row.kind].full}>
        <span
          className={cn(
            "shrink-0 text-(length:--text-2xs) text-muted-foreground",
            row.kind === "steering" && "font-medium text-accent-foreground",
          )}
        >
          {WHEN[row.kind].short}
        </span>
      </Tip>
      {/* On a phone the message takes the full width of a line of its own under its tag and buttons. */}
      <span className="flex min-w-0 flex-1 items-center gap-1.5 max-md:order-1 max-md:basis-full max-md:pl-6">
        {row.images.length === 0 ? null : (
          <ImageStrip
            className="shrink-0 flex-nowrap"
            images={numbered(row.images)}
            label={`Queued images: ${row.images.length}`}
            small
          />
        )}
        {line !== "" ? (
          // A phone has no tooltip: there the message wraps on up to two lines instead of cutting to a few words.
          <Tip text={line}>
            <span className="truncate pointer-coarse:line-clamp-2 pointer-coarse:break-words pointer-coarse:whitespace-normal">
              {line}
            </span>
          </Tip>
        ) : (
          // Pictures alone: the queue's text is empty, so the row says what it holds; pictures sent from elsewhere
          // reach this page without their bytes.
          <span className="flex min-w-0 items-center gap-1 text-muted-foreground">
            {row.images.length === 0 ? (
              <ImageIcon aria-hidden="true" className="size-3.5 shrink-0" />
            ) : null}
            <span className="truncate">
              {row.images.length > 1 ? `${row.images.length} images` : "Image"}
            </span>
          </span>
        )}
        {row.state === "sending" ? (
          <span className="shrink-0 text-xs text-muted-foreground">· sending…</span>
        ) : null}
      </span>
      {row.state === "failed" && sent !== undefined ? (
        // On a phone the failure and its recovery take a line of their own under the message, so Retry stays on screen,
        // and the reason wraps there in full: a phone shows no tooltip.
        <span className="flex shrink-0 items-center gap-1 max-md:order-last max-md:w-full max-md:items-start max-md:pl-6">
          <Tip text={sent.error ?? undefined}>
            <span className="max-w-48 truncate text-xs max-md:max-w-none max-md:min-w-0 max-md:flex-1 max-md:self-center max-md:whitespace-normal">
              Not sent: {sent.error}
            </span>
          </Tip>
          <Button onClick={() => resend(sent.cid)} size="inline" variant="outline">
            Retry
          </Button>
          <Button onClick={() => dismiss(sent.cid)} size="inline" variant="ghost">
            Dismiss
          </Button>
        </span>
      ) : row.state === "sending" ? (
        <Spinner aria-hidden="true" className="size-3.5 shrink-0" />
      ) : (
        <span className="flex shrink-0 items-center max-md:ml-auto">
          <StopAndSend busy={busy} disabled={pending !== null} head={head} onDeliver={onDeliver} />
          <Button
            aria-busy={busy}
            aria-label={`Remove from the queue: ${head}`}
            className={ROW_BUTTON}
            disabled={pending !== null}
            onClick={onRemove}
            size="dense"
            iconOnly
            title="Remove from the queue"
            variant="ghost"
          >
            <XIcon aria-hidden="true" />
          </Button>
        </span>
      )}
    </div>
  );
}

/** How long a first press of Stop and send waits for the second. */
const STOP_AND_SEND_CONFIRM_MS = 2_000;

/**
 * A queued message's Stop and send: it stops the running turn, so it takes two presses as the composer's Stop does, and
 * wears Stop's square, not Send's arrow. The first press arms it (its tone turns, a `Press again` line shows beside it,
 * its name and tooltip say to press again), the second within `STOP_AND_SEND_CONFIRM_MS` sends; one stray tap never
 * stops a turn.
 */
function StopAndSend({
  busy,
  disabled,
  head,
  onDeliver,
}: {
  readonly busy: boolean;
  readonly disabled: boolean;
  readonly head: string;
  readonly onDeliver: () => void;
}) {
  const [armed, setArmed] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const press = () => {
    clearTimeout(timer.current);
    if (armed) {
      setArmed(false);
      onDeliver();
      return;
    }
    setArmed(true);
    timer.current = setTimeout(() => setArmed(false), STOP_AND_SEND_CONFIRM_MS);
  };
  return (
    <>
      {armed ? (
        <span aria-hidden="true" className="mr-1 text-(length:--text-2xs) text-destructive">
          Press again
        </span>
      ) : null}
      <Tooltip>
        <TooltipTrigger
          delay={0}
          render={
            <Button
              aria-busy={busy}
              aria-label={
                armed ? `Press again to stop the turn and send: ${head}` : `Stop and send: ${head}`
              }
              className={cn(
                ROW_BUTTON,
                armed && "bg-destructive-soft text-destructive ring-1 ring-destructive-border",
              )}
              disabled={disabled}
              onClick={press}
              size="dense"
              iconOnly
              variant="ghost"
            />
          }
        >
          {busy ? (
            <Spinner aria-hidden="true" />
          ) : (
            <SquareIcon aria-hidden="true" className={armed ? "fill-current" : undefined} />
          )}
        </TooltipTrigger>
        <TooltipContent>
          {armed
            ? "Press again to stop the running turn and send this message now"
            : "Stop the running turn and send this message now (press twice)"}
        </TooltipContent>
      </Tooltip>
    </>
  );
}
