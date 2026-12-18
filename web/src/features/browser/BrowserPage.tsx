import type { BrowserState, BrowserTab } from "@overlord/api/browser/browser";
import { groupByOwner } from "@overlord/core/browser/live";
import { GlobeIcon, TriangleAlertIcon, XIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { InlineCode } from "@/components/atoms/InlineCode";
import { EmptyState } from "@/components/molecules/EmptyState";
import { PageHeader } from "@/components/organisms/PageHeader";

function TabRow({
  tab,
  onOpen,
  onClose,
}: {
  readonly tab: BrowserTab;
  readonly onOpen: (tab: BrowserTab) => void;
  readonly onClose: (tab: BrowserTab) => void;
}) {
  return (
    <li className="flex items-center gap-2">
      <button
        className="flex w-full min-w-0 flex-1 items-center gap-3 rounded-lg border border-border bg-card px-3 py-2 text-left transition-colors hover:border-border-strong hover:bg-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:min-h-11"
        onClick={() => onOpen(tab)}
        type="button"
      >
        <GlobeIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="truncate text-sm font-medium">
            {tab.title === "" ? "Untitled tab" : tab.title}
          </span>
          <span className="truncate font-mono text-xs text-muted-foreground">{tab.url}</span>
        </span>
        {tab.held ? <Badge variant="warn">Held by you</Badge> : null}
      </button>
      <Button
        aria-label={`Close ${tab.title === "" ? "untitled tab" : tab.title}`}
        onClick={() => onClose(tab)}
        size="icon"
        title="Close this tab, whoever drives it"
        variant="outline"
      >
        <XIcon aria-hidden="true" />
      </Button>
    </li>
  );
}

/** What the page says in place of its list, null when there are tabs to list. */
function emptyOf(state: BrowserState, session: string | null, onShowAll: () => void) {
  if (!state.enabled) {
    return (
      <EmptyState
        description={
          <>
            Agents have no browser of their own on this host. Set the host setting{" "}
            <InlineCode>browser.socket</InlineCode> to the socket of a Chrome to turn it on.
          </>
        }
        icon={<GlobeIcon />}
        title="No server browser"
      />
    );
  }
  if (!state.up) {
    return (
      <EmptyState
        description="The browser's host does not answer on its socket. Its tabs show here again once it does."
        icon={<TriangleAlertIcon />}
        title="The browser is not answering"
      />
    );
  }
  if (state.tabs.length === 0) {
    return (
      <EmptyState
        description="Pages sessions open through the server browser show here, with a way to take them over."
        icon={<GlobeIcon />}
        title="No tabs open"
      />
    );
  }
  if (session !== null && !state.tabs.some((tab) => tab.owner === session)) {
    return (
      <EmptyState
        action={
          <Button onClick={onShowAll} size="sm" variant="outline">
            Show every tab
          </Button>
        }
        description="This session has no page open in the server browser."
        icon={<GlobeIcon />}
        title={`No tabs for ${session}`}
      />
    );
  }
  return null;
}

/**
 * The Browser page: the server browser's open tabs, grouped by the session that drives each (a tab the user opened
 * last), each one opening as a live view in the right dock. `session` narrows the list to one session's tabs.
 */
export function BrowserPage({
  state,
  session = null,
  onOpen,
  onClose,
  onShowAll,
}: {
  readonly state: BrowserState;
  readonly session?: string | null;
  readonly onOpen: (tab: BrowserTab) => void;
  /** Closes a tab whoever drives it. */
  readonly onClose: (tab: BrowserTab) => void;
  /** Drops the session filter. */
  readonly onShowAll: () => void;
}) {
  const empty = emptyOf(state, session, onShowAll);
  const groups = groupByOwner(state.tabs).filter(
    (group) => session === null || group.session === session,
  );
  return (
    <div className="flex min-h-full flex-col gap-4">
      <PageHeader title={session === null ? "Browser" : `Browser · ${session}`} />
      {empty ?? (
        <div className="flex flex-col gap-5">
          {session === null ? null : (
            <Button className="w-fit" onClick={onShowAll} size="sm" variant="ghost">
              Show every tab
            </Button>
          )}
          {groups.map((group) => (
            <section
              aria-label={group.session === null ? "Opened by you" : `Driven by ${group.session}`}
              className="flex flex-col gap-2"
              key={group.session ?? ""}
            >
              <h2 className="text-xs font-medium text-muted-foreground">
                {group.session === null ? "Opened by you" : group.session}
              </h2>
              <ul className="flex flex-col gap-2">
                {group.tabs.map((tab) => (
                  <TabRow key={tab.id} onClose={onClose} onOpen={onOpen} tab={tab} />
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
