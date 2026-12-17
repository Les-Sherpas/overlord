import { kindWord, type NoticeEntry, popOf } from "@overlord/core/notify/notify";
import { cn } from "cn";
import { XIcon } from "lucide-react";
import { useEffect, useSyncExternalStore } from "react";
import { Button } from "@/components/ui/button";
import { createListeners } from "@/lib/listeners";
import { notifications, useNotifications } from "@/lib/notify";
import { Details } from "./Details";
import { KIND_BORDER, KIND_TONE, NoticeMark } from "./NoticeMark";
import { notifyUiText } from "./notify.i18n";
import { useSwipe } from "./useSwipe";

/**
 * The main session's chats on screen: while one is, nothing pops up over it (DESIGN.md's rule one). What would have popped
 * up waits in the centre, counted on the bell, and pops up once the owner leaves the chat.
 */
let mainChats = 0;
const { notify: mainChatsChanged, subscribe: subscribeMainChats } = createListeners();

/** Whether the main session's chat is on screen, so no pop-up shows (and Escape has none to dismiss). */
export function overMainChat(): boolean {
  return mainChats > 0;
}

/** Mounted by the main session's chat: no pop-up covers it while it is on screen. */
export function NoPopUpOverChat() {
  useEffect(() => {
    mainChats += 1;
    mainChatsChanged();
    return () => {
      mainChats -= 1;
      mainChatsChanged();
    };
  }, []);
  return null;
}

/** The pop-up's kind line: what it is, and whose ("FAILED · ACCOUNT", "NEEDS YOU · PUZZLEDCARSON"). */
function kindLine(entry: NoticeEntry): string {
  const { notice } = entry;
  return `${kindWord(notice.kind)} · ${notice.kind === "decision" ? (notice.session ?? notice.area) : notice.area}`;
}

/** Its buttons, at most two: running one answers the pop-up (a decision is gone, a failure kept read in the centre). */
function Actions({ entry }: { readonly entry: NoticeEntry }) {
  const { action, secondary } = entry.notice;
  if (action === undefined && secondary === undefined) {
    return null;
  }
  const answer = (run: () => void) => {
    run();
    if (entry.notice.kind === "decision") {
      notifications.remove(entry.id);
    } else {
      notifications.dismiss(entry.id);
    }
  };
  return (
    <span className="col-span-2 col-start-2 flex flex-wrap gap-1.5 pt-2 max-md:*:flex-1">
      {secondary === undefined ? null : (
        <Button onClick={() => answer(secondary.run)} size="sm" variant="outline">
          {secondary.label}
        </Button>
      )}
      {action === undefined ? null : (
        <Button onClick={() => answer(action.run)} size="sm">
          {action.label}
        </Button>
      )}
    </span>
  );
}

/**
 * The one pop-up, top centre under the header line, far from the composer: a failure the owner caused (`role=alert`)
 * or a decision waiting on them (`role=alertdialog`; the focus stays where it was). Its kind line, title, two lines of
 * body, Details, up to two buttons and "+N more" for what waits behind it. Dismissing it (×, Escape, a swipe up)
 * keeps it in the centre, read. A repeat nudges it once. Nothing pops up while the centre is open, nor over the main
 * session's chat (`NoPopUpOverChat`).
 */
export function PopUp() {
  const state = useNotifications();
  const overChat = useSyncExternalStore(subscribeMainChats, overMainChat);
  const shown = overChat ? null : popOf(state);
  const entry = shown?.entry;
  const swipe = useSwipe("up", () => {
    if (entry !== undefined) {
      notifications.dismiss(entry.id);
    }
  });
  if (shown === null || entry === undefined) {
    return null;
  }
  const { notice } = entry;
  const titleId = `notify-pop-title-${entry.id}`;
  const bodyId = `notify-pop-body-${entry.id}`;
  // A failure is read as it appears, whole; a decision is a dialog named by its title and described by its body.
  const roleProps =
    notice.kind === "decision"
      ? {
          "aria-describedby": notice.body === undefined ? undefined : bodyId,
          "aria-labelledby": titleId,
          role: "alertdialog",
        }
      : { role: "alert" };
  return (
    <div className="pointer-events-none fixed inset-x-0 top-14 z-overlay flex justify-center px-3 max-md:top-16 max-md:px-2">
      <div
        className={cn(
          "pointer-events-auto relative grid w-[min(520px,100%)] touch-pan-x grid-cols-[1.375rem_minmax(0,1fr)_auto] items-start gap-x-2.5 gap-y-0.5 rounded-xl border-[1.5px] bg-popover py-3 pr-2 pl-3.5 text-popover-foreground shadow-lg",
          entry.again === 0
            ? "animate-in duration-(--motion-slow) ease-(--ease-out) fade-in-0 slide-in-from-top-3"
            : "animate-notify-nudge",
          KIND_BORDER[notice.kind],
        )}
        data-kind={notice.kind}
        data-notify=""
        // Remounted by a repeat, so the nudge plays again.
        key={`${entry.id}:${entry.again}`}
        {...roleProps}
        {...swipe}
      >
        <NoticeMark className="row-span-2 mt-px size-5.5" kind={notice.kind} />
        <span
          className={cn("text-2xs font-semibold tracking-wide uppercase", KIND_TONE[notice.kind])}
        >
          {kindLine(entry)}
        </span>
        <Button
          aria-label={notifyUiText("dismissKeep", { title: notice.title })}
          className="row-span-2 text-muted-foreground"
          onClick={() => notifications.dismiss(entry.id)}
          size="icon"
          variant="ghost"
        >
          <XIcon aria-hidden="true" />
        </Button>
        <span className="col-start-2 truncate text-sm font-semibold" id={titleId}>
          {notice.title}
          {entry.count > 1 ? (
            <span className="font-semibold text-muted-foreground"> ×{entry.count}</span>
          ) : null}
        </span>
        {notice.body === undefined ? null : (
          <span
            className={cn(
              "col-span-2 col-start-2 text-sm text-muted-foreground",
              notice.mono ? "truncate font-mono text-xs" : "line-clamp-2",
            )}
            id={bodyId}
          >
            {notice.body}
          </span>
        )}
        {notice.details === undefined ? null : (
          <span className="col-span-2 col-start-2 min-w-0">
            <Details text={notice.details} />
          </span>
        )}
        <Actions entry={entry} />
        {shown.more === 0 ? null : (
          <button
            className="absolute -bottom-3 left-1/2 h-6 -translate-x-1/2 rounded-full border border-border bg-card px-2.5 text-2xs font-semibold whitespace-nowrap text-foreground shadow-xs hover:bg-muted pointer-coarse:h-11"
            onClick={() => notifications.skip()}
            type="button"
          >
            {notifyUiText("more", { n: shown.more })}
          </button>
        )}
      </div>
    </div>
  );
}
