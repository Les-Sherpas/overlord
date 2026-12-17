import { useNeeds } from "@overlord/core/home/useNeeds";
import { type CentreFilter, type CentreGroup, centreOf } from "@overlord/core/notify/centre";
import { kindWord, type NoticeEntry } from "@overlord/core/notify/notify";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { useRouter } from "@tanstack/react-router";
import { cn } from "cn";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/ui/button";
import { AskRow } from "@/features/asks/AskRow";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { notifications, useNotifications } from "@/lib/notify";
import { Details } from "./Details";
import { NoticeMark } from "./NoticeMark";
import { notifyUiText } from "./notify.i18n";

const FILTERS: readonly {
  readonly value: CentreFilter;
  readonly key: "all" | "unread" | "needsYou";
}[] = [
  { key: "all", value: "all" },
  { key: "unread", value: "unread" },
  { key: "needsYou", value: "needs" },
];

// i18n-ignore: the app's name heads its own notifications
const APP = "Overlord";
const PRIMARY = "default";
const SECONDARY = "outline";

const SECTION =
  "flex items-center gap-1.5 px-3 pt-3 pb-1 text-2xs font-semibold tracking-wide text-muted-foreground uppercase";
const GROUP = "mx-2 mt-1.5 overflow-hidden rounded-xl border border-border bg-card";

/** One notification: its mark, title, age, two lines of body, Details and buttons; read once it has been pointed at or focused. */
function Row({ entry, now }: { readonly entry: NoticeEntry; readonly now: number }) {
  const { notice } = entry;
  const read = () => notifications.markRead(entry.id);
  return (
    <li
      className={cn(
        "relative grid grid-cols-[1rem_minmax(0,1fr)_auto] gap-x-2 gap-y-px border-t border-border-faint py-2 pr-2 pl-2.5 text-sm first:border-t-0",
        notice.kind === "decision" && "bg-purple-soft/55",
      )}
      data-kind={notice.kind}
      data-unread={entry.read ? undefined : ""}
      onFocus={read}
      onPointerEnter={read}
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
          {notifyUiText(entry.read ? "srKind" : "srKindUnread", {
            kind: kindWord(notice.kind),
          })}{" "}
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
      {notice.action === undefined && notice.secondary === undefined ? null : (
        <span className="col-span-2 col-start-2 flex flex-wrap gap-1.5 pt-1.5">
          {[notice.secondary, notice.action].map((button, i) =>
            button === undefined ? null : (
              <Button
                key={button.label}
                variant={i === 1 ? PRIMARY : SECONDARY}
                onClick={() => {
                  button.run();
                  if (notice.kind === "decision") {
                    notifications.remove(entry.id);
                  } else {
                    read();
                  }
                }}
                size="xs"
              >
                {button.label}
              </Button>
            ),
          )}
        </span>
      )}
    </li>
  );
}

/** A session's (or the app's) notifications under one head: its name, its ticket and how many. */
function Group({ group, now }: { readonly group: CentreGroup; readonly now: number }) {
  return (
    <section
      aria-label={[group.session ?? APP, group.ticket].filter(Boolean).join(" · ")}
      className={GROUP}
    >
      <header className="flex min-h-8 items-center gap-2 border-b border-border-faint bg-sidebar px-2.5 py-1 text-xs text-muted-foreground">
        <span className="font-semibold text-foreground">{group.session ?? APP}</span>
        <span className="min-w-0 flex-1 truncate font-mono text-2xs">{group.ticket ?? ""}</span>
        <span className="tabular-nums">{group.entries.length}</span>
      </header>
      <ul>
        {group.entries.map((entry) => (
          <Row entry={entry} key={entry.id} now={now} />
        ))}
      </ul>
    </section>
  );
}

/** The decisions first: the open asks as the home lists them (one tap, or the ask dialog), then the others waiting. */
function NeedsYouSection({
  asks,
  decisions,
  now,
}: {
  readonly asks: ReactNode;
  readonly decisions: readonly NoticeEntry[];
  readonly now: number;
}) {
  return (
    <>
      <h3 className={cn(SECTION, "text-purple")}>
        <NoticeMark className="size-3.5" kind="decision" />
        {notifyUiText("needsYou")}
      </h3>
      <div className={GROUP}>
        {asks}
        {decisions.length === 0 ? null : (
          <ul>
            {decisions.map((entry) => (
              <Row entry={entry} key={entry.id} now={now} />
            ))}
          </ul>
        )}
      </div>
    </>
  );
}

/**
 * The notification centre, the dock's Notifications tab: All, Unread or Needs you, and Mark all read; then what needs
 * the owner (the open asks, read from the snapshot as the home lists them, and the other decisions), then everything
 * else grouped by session and ticket under a time heading. A row is read once pointed at or focused, never on open.
 */
export function Centre({ project }: { readonly project: string }) {
  const router = useRouter();
  const state = useNotifications();
  const now = useNowEvery(AGE_STEP_MS);
  const [filter, setFilter] = useState<CentreFilter>("all");
  const read = useNeeds(project);
  const asks = read?.needs.asks ?? [];
  const centre = centreOf(state.entries, filter, now);
  // The open asks answer through the ask dialog the other pages use, which lives in the page frame wrapped round them.
  const askRows =
    read === null || asks.length === 0 ? null : (
      <WorkspacePage
        asks={read.panel.asks}
        hrefOf={(link: PanelLink) => router.buildLocation(link).href}
        open={(link: PanelLink) => void router.navigate(link)}
        project={project}
        queue={asks}
        vocab={read.panel.vocab}
      >
        <ul className="divide-y divide-border-faint px-2.5 text-sm">
          {asks.map((ask, i) => (
            <AskRow ask={ask} first={i === 0} key={ask.id} />
          ))}
        </ul>
      </WorkspacePage>
    );
  const empty = askRows === null && centre.decisions.length === 0 && centre.sections.length === 0;
  const body = (
    <div className="flex min-h-0 flex-1 flex-col">
      <div
        className="flex shrink-0 items-center gap-0.5 border-b border-border-faint px-2.5 py-2"
        aria-label={notifyUiText("show")}
        role="toolbar"
      >
        {FILTERS.map(({ key, value }) => (
          <button
            aria-pressed={filter === value}
            className="h-6.5 rounded-full px-2.5 text-xs font-medium text-muted-foreground hover:text-foreground aria-pressed:bg-accent aria-pressed:font-semibold aria-pressed:text-accent-foreground pointer-coarse:h-11"
            key={value}
            onClick={() => setFilter(value)}
            type="button"
          >
            {notifyUiText(key)}
          </button>
        ))}
        <span className="flex-1" />
        <Button onClick={() => notifications.markAllRead()} size="xs" variant="ghost">
          {notifyUiText("markAllRead")}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto pb-3">
        {askRows === null && centre.decisions.length === 0 ? null : (
          <NeedsYouSection asks={askRows} decisions={centre.decisions} now={now} />
        )}
        {centre.sections.map((section) => (
          <div key={section.label}>
            <h3 className={SECTION}>{section.label}</h3>
            {section.groups.map((group) => (
              <Group group={group} key={`${group.session}\n${group.ticket}`} now={now} />
            ))}
          </div>
        ))}
        {empty ? (
          <p className="px-5 py-8 text-center text-sm text-muted-foreground">
            <b className="mb-1 block font-semibold text-foreground">
              {notifyUiText("allCaughtUp")}
            </b>
            {notifyUiText("emptyHint")}
          </p>
        ) : null}
      </div>
    </div>
  );
  return body;
}
