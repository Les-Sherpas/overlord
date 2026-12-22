import { useNeeds } from "@overlord/core/home/useNeeds";
import { type CentreFilter, type CentreGroup, centreOf } from "@overlord/core/notify/centre";
import { KIND_WORD, type NoticeEntry } from "@overlord/core/notify/notify";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { useRouter } from "@tanstack/react-router";
import { cn } from "cn";
import { type ReactNode, useCallback, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { AskPointerRow } from "@/features/asks/AskPointerRow";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { notifications, useNotifications } from "@/lib/notify";
import { Details } from "./Details";
import { NoticeMark } from "./NoticeMark";

const FILTERS: readonly { readonly value: CentreFilter; readonly label: string }[] = [
  { label: "All", value: "all" },
  { label: "Unread", value: "unread" },
  { label: "Needs you", value: "needs" },
];

const SECTION = "flex items-center gap-1.5 px-3 pt-3 pb-1";
const GROUP = "mx-2 mt-1.5 overflow-hidden rounded-xl border border-border bg-card";

type Interact = (source: "pointer" | "focus", id: number, active: boolean) => void;
type MarkRead = (id: number, focusedTrigger: HTMLElement | null) => void;

/** One notification: its mark, title, age, two lines of body, Details and buttons. */
function Row({
  entry,
  interact,
  markRead,
  now,
}: {
  readonly entry: NoticeEntry;
  readonly interact: Interact;
  readonly markRead: MarkRead;
  readonly now: number;
}) {
  const { id, notice } = entry;
  const hasActions = notice.action !== undefined || notice.secondary !== undefined;
  const allowsExplicitRead = !hasActions && notice.details === undefined;
  const showMarkRead = allowsExplicitRead && !entry.read;
  // Moving to a different age section replaces this row without necessarily firing blur or pointer leave.
  const rowRef = useCallback(
    () => () => {
      interact("focus", id, false);
      interact("pointer", id, false);
    },
    [id, interact],
  );
  return (
    <li
      ref={rowRef}
      className="relative grid grid-cols-[1rem_minmax(0,1fr)_auto] gap-x-2 gap-y-px border-t border-border-faint py-2 pr-2 pl-2.5 text-sm first:border-t-0"
      data-kind={notice.kind}
      data-unread={entry.read ? undefined : ""}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) {
          interact("focus", id, false);
        }
      }}
      onFocus={() => {
        // Reaching the mark-as-read control is not the same as activating it.
        if (!allowsExplicitRead) interact("focus", id, true);
      }}
      onPointerEnter={(event) => {
        if (event.pointerType !== "touch") interact("pointer", id, true);
      }}
      onPointerLeave={(event) => {
        if (event.pointerType !== "touch") interact("pointer", id, false);
      }}
    >
      {entry.read ? null : (
        <span
          aria-hidden="true"
          className="absolute top-3.5 left-0.75 size-1 rounded-full bg-primary"
        />
      )}
      <NoticeMark className="mt-0.5 size-4" kind={notice.kind} />
      <span className={cn("truncate", entry.read ? "font-medium" : "font-semibold")}>
        <span className="sr-only">
          {KIND_WORD[notice.kind]}
          {entry.read ? "" : ", unread"}:{" "}
        </span>
        {notice.title}
        {entry.count > 1 ? ` ×${entry.count}` : ""}
      </span>
      <span className="pt-0.5 text-2xs text-subtle-foreground tabular-nums">
        {agoPast(entry.last, now)}
      </span>
      {notice.body === undefined ? null : (
        <span
          className={cn(
            "col-start-2 text-xs text-muted-foreground",
            notice.mono ? "truncate font-mono" : "line-clamp-2",
          )}
        >
          {notice.body}
        </span>
      )}
      {notice.details === undefined ? null : (
        <span className="col-span-2 col-start-2 min-w-0">
          <Details text={notice.details} />
        </span>
      )}
      {showMarkRead ? (
        <div className="col-span-2 col-start-2 pt-1.5">
          <Button
            aria-label={`Mark as read: ${notice.title}`}
            onClick={(event) => {
              const trigger = event.currentTarget;
              // Native keyboard activation clicks without a pointer click count.
              markRead(
                id,
                event.detail === 0 && trigger.ownerDocument.activeElement === trigger
                  ? trigger
                  : null,
              );
            }}
            size="inline"
            variant="ghost"
          >
            Mark as read
          </Button>
        </div>
      ) : hasActions ? (
        <span className="col-span-2 col-start-2 flex flex-wrap gap-1.5 pt-1.5">
          {[notice.secondary, notice.action].map((button, i) =>
            button === undefined ? null : (
              <Button
                key={button.label}
                onClick={() => {
                  button.run();
                  notifications.markRead(id);
                }}
                size="inline"
                variant={i === 1 ? "default" : "outline"}
              >
                {button.label}
              </Button>
            ),
          )}
        </span>
      ) : null}
    </li>
  );
}

/** A session's (or the app's) notifications under one head: its name, its ticket and how many. */
function Group({
  group,
  interact,
  markRead,
  now,
}: {
  readonly group: CentreGroup;
  readonly interact: Interact;
  readonly markRead: MarkRead;
  readonly now: number;
}) {
  return (
    <section
      aria-label={[group.session ?? "Overlord", group.ticket].filter(Boolean).join(" · ")}
      className={GROUP}
    >
      <header className="flex min-h-8 items-center gap-2 border-b border-border-faint bg-sidebar px-2.5 py-1 text-xs text-muted-foreground">
        <span className="font-semibold text-foreground">{group.session ?? "Overlord"}</span>
        <span className="min-w-0 flex-1 truncate font-mono text-2xs">{group.ticket ?? ""}</span>
        <span className="tabular-nums">{group.entries.length}</span>
      </header>
      <ul>
        {group.entries.map((entry) => (
          <Row entry={entry} interact={interact} key={entry.id} markRead={markRead} now={now} />
        ))}
      </ul>
    </section>
  );
}

/** The open asks first, as the home lists them: each opens its Questions row. */
function NeedsYouSection({ asks }: { readonly asks: ReactNode }) {
  return (
    <>
      <SectionHeading className={SECTION} size="2xs" tone="attention">
        <NoticeMark className="size-3.5" kind="needs" />
        Needs you
      </SectionHeading>
      <div className={GROUP}>{asks}</div>
    </>
  );
}

function useRowEngagement() {
  const [hovered, setHovered] = useState<number | null>(null);
  const [focused, setFocused] = useState<number | null>(null);
  const interact = useCallback<Interact>((source, id, active) => {
    const set = source === "pointer" ? setHovered : setFocused;
    set((current) => (active ? id : current === id ? null : current));
  }, []);
  // Commit visibility before updating the external store's unread filter.
  useLayoutEffect(() => {
    if (hovered !== null) {
      notifications.markRead(hovered);
    }
    if (focused !== null && focused !== hovered) {
      notifications.markRead(focused);
    }
  }, [hovered, focused]);
  return {
    interact,
    keepVisible: (id: number) => id === hovered || id === focused,
    reset: () => {
      setHovered(null);
      setFocused(null);
    },
  };
}

/**
 * The notification centre, the dock's Notifications tab: All, Unread or Needs you, and Mark all read; then the open
 * asks (read from the snapshot as the home lists them), then everything else grouped by session and ticket under a
 * time heading. Hovering a row or focusing its built-in controls marks it read. A plain row also offers a deliberate
 * Mark as read action; neither opening the centre nor tapping the row text marks it read.
 */
export function Centre({ project }: { readonly project: string }) {
  const router = useRouter();
  const state = useNotifications();
  const now = useNowEvery(AGE_STEP_MS);
  const [filter, setFilter] = useState<CentreFilter>("all");
  const selectedFilter = useRef<HTMLButtonElement>(null);
  const displacedTrigger = useRef<HTMLElement | null>(null);
  const markRead = useCallback<MarkRead>((id, focusedTrigger) => {
    displacedTrigger.current = focusedTrigger;
    notifications.markRead(id);
  }, []);
  useLayoutEffect(() => {
    const trigger = displacedTrigger.current;
    displacedTrigger.current = null;
    // All drops only the button; Unread drops the row. Don't override another focus target.
    if (trigger !== null && !trigger.isConnected) {
      const doc = trigger.ownerDocument;
      if (doc.activeElement === doc.body) selectedFilter.current?.focus();
    }
  });
  const engagement = useRowEngagement();
  const read = useNeeds(project);
  const asks = read?.needs.asks ?? [];
  const sections = centreOf(state.entries, filter, now, engagement.keepVisible);
  const askRows =
    read === null || asks.length === 0 ? null : (
      <WorkspacePage
        asks={read.panel.asks}
        hrefOf={(link: PanelLink) => router.buildLocation(link).href}
        open={(link: PanelLink) => void router.navigate(link)}
        project={project}
        vocab={read.panel.vocab}
      >
        <ul className="divide-y divide-border-faint px-2.5 text-sm">
          {asks.map((ask, i) => (
            <AskPointerRow ask={ask} first={i === 0} key={ask.id} />
          ))}
        </ul>
      </WorkspacePage>
    );
  const empty = askRows === null && sections.length === 0;
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div
        className="flex shrink-0 items-center gap-0.5 border-b border-border-faint px-2.5 py-2"
        aria-label="Show"
        role="toolbar"
      >
        {FILTERS.map(({ label, value }) => (
          <Button
            aria-pressed={filter === value}
            className="rounded-full px-2.5 font-medium"
            key={value}
            onClick={() => {
              setFilter(value);
              engagement.reset();
            }}
            ref={filter === value ? selectedFilter : undefined}
            size="inline"
            variant="quiet"
          >
            {label}
          </Button>
        ))}
        <span className="flex-1" />
        <Button onClick={() => notifications.markAllRead()} size="inline" variant="ghost">
          Mark all read
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto pb-3">
        {askRows === null ? null : <NeedsYouSection asks={askRows} />}
        {sections.map((section) => (
          <div key={section.label}>
            <SectionHeading className={SECTION} size="2xs">
              {section.label}
            </SectionHeading>
            {section.groups.map((group) => (
              <Group
                group={group}
                interact={engagement.interact}
                key={`${group.session}\n${group.ticket}`}
                markRead={markRead}
                now={now}
              />
            ))}
          </div>
        ))}
        {empty ? (
          <p className="px-5 py-8 text-center text-sm text-muted-foreground">
            <b className="mb-1 block font-semibold text-foreground">All caught up</b>
            Failures you caused also pop up; everything else waits here.
          </p>
        ) : null}
      </div>
    </div>
  );
}
