import type { NoticeEntry } from "@overlord/core/notify/notify";
import { cn } from "cn";
import { Undo2Icon, XIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { notifications } from "@/lib/notify";
import { NoticeMark } from "./NoticeMark";
import { type CountdownMemory, useCountdown } from "./useCountdown";
import { useSwipe } from "./useSwipe";

/** A countdown's time left as a 2px bar along the bottom edge, draining, and visibly still while paused. */
function Drain({
  elapsed,
  ms,
  paused,
  restart,
}: {
  readonly elapsed: number;
  readonly ms: number;
  readonly paused: boolean;
  readonly restart: number;
}) {
  return Number.isFinite(ms) ? (
    <span
      aria-hidden="true"
      className="absolute inset-x-0 bottom-0 h-0.5 origin-left animate-notify-drain bg-current opacity-60"
      key={restart}
      style={{
        animationDelay: `${-elapsed}ms`,
        animationDuration: `${ms}ms`,
        animationPlayState: paused ? "paused" : "running",
      }}
    />
  ) : null;
}

/**
 * The Undo bar: the owner's own change that can still be taken back. A countdown pauses under the pointer, under focus
 * and while the tab is hidden unless the action has a fixed deadline. Undo takes it back; × or a swipe lets it stand.
 */
export function UndoBar({
  entry,
  memory,
}: {
  readonly entry: NoticeEntry;
  readonly memory?: CountdownMemory;
}) {
  const { notice } = entry;
  const undo = notice.undo;
  const ms = undo?.ms ?? 0;
  const { elapsed, handlers, paused } = useCountdown({
    expiresAt: undo?.expiresAt,
    id: entry.id,
    memory,
    ms,
    onDone: () => notifications.dismiss(entry.id),
    restart: entry.again,
  });
  const swipe = useSwipe("right", () => notifications.dismiss(entry.id));
  return (
    <div
      aria-label={notice.title}
      className="relative flex min-h-9 touch-pan-y items-center gap-2 overflow-hidden rounded-lg bg-foreground py-1 pr-1 pl-2.5 text-sm text-background animate-in duration-(--motion-duration) fade-in-0"
      role="toolbar"
      {...handlers}
      {...swipe}
    >
      <span className="min-w-0 flex-1 truncate">
        <b className="font-semibold">{notice.title}</b>
        {notice.body === undefined ? null : ` · ${notice.body}`}
      </span>
      {undo === undefined ? null : (
        <Button
          className="border-background/35 bg-transparent text-background hover:bg-background/15 hover:text-background"
          onClick={() => {
            if (undo.expiresAt !== undefined && Date.now() >= undo.expiresAt) {
              notifications.dismiss(entry.id);
              return;
            }
            undo.run();
            notifications.remove(entry.id);
          }}
          size="dense"
          variant="outline"
        >
          <Undo2Icon aria-hidden="true" />
          {undo.label ?? "Undo"}
        </Button>
      )}
      <Button
        aria-label={`Dismiss ${notice.title}`}
        className="border-transparent bg-transparent text-background hover:bg-background/15 hover:text-background"
        onClick={() => notifications.dismiss(entry.id)}
        size="control"
        iconOnly
        variant="ghost"
      >
        <XIcon aria-hidden="true" />
      </Button>
      <Drain elapsed={elapsed} ms={ms} paused={paused} restart={entry.again} />
    </div>
  );
}

/** A success the owner caused, said once on a small pill for `ms`; not kept unless it carries Details. */
export function Receipt({
  entry,
  memory,
  ms,
}: {
  readonly entry: NoticeEntry;
  readonly memory?: CountdownMemory;
  readonly ms: number;
}) {
  const { notice } = entry;
  useCountdown({
    id: entry.id,
    memory,
    ms,
    onDone: () => notifications.dismiss(entry.id),
    restart: entry.again,
  });
  return (
    <span
      className="pointer-events-none inline-flex self-center h-6 max-w-full items-center gap-1.5 rounded-full border border-ok-border bg-card pr-2.5 pl-1.5 text-xs font-semibold text-foreground shadow-xs animate-in duration-(--motion-duration) fade-in-0"
      data-kind={notice.kind}
      data-testid="notify-receipt"
    >
      <NoticeMark className="size-3.5" kind={notice.kind} />
      <span className="shrink-0">
        {notice.title}
        {entry.count > 1 ? ` ×${entry.count}` : ""}
      </span>
      {notice.body === undefined ? null : (
        <span
          className={cn(
            "min-w-0 truncate font-normal text-muted-foreground",
            notice.mono && "font-mono",
          )}
        >
          {notice.body}
        </span>
      )}
    </span>
  );
}

/** Work in flight, where the work is: its title, what it is on, and a bar that pulses until the outcome replaces it. */
export function ProgressLine({ entry }: { readonly entry: NoticeEntry }) {
  const { notice } = entry;
  return (
    <div
      className="relative flex min-h-8 items-center gap-2 overflow-hidden rounded-lg border border-border bg-card px-2.5 py-1 text-xs"
      data-testid="notify-progress"
    >
      <NoticeMark className="size-4" kind="loading" />
      <span className="min-w-0 flex-1 truncate">{notice.title}</span>
      {notice.body === undefined ? null : (
        <span className="max-w-1/2 truncate text-muted-foreground tabular-nums">{notice.body}</span>
      )}
      <span aria-hidden="true" className="absolute inset-x-0 bottom-0 h-0.5 bg-accent">
        <span className="block h-full w-full animate-pulse bg-primary" />
      </span>
    </div>
  );
}
