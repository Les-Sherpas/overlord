import type { BrowserState, BrowserTab } from "@overlord/api/browser/browser";
import { groupByOwner } from "@overlord/core/browser/live";
import { GlobeIcon, TriangleAlertIcon } from "lucide-react";
import { PageHeader } from "@/components/page/PageHeader";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Code, TableEmpty } from "@/features/table/TableEmpty";
import { browserText } from "./browser.i18n";

function TabRow({
  tab,
  onOpen,
}: {
  readonly tab: BrowserTab;
  readonly onOpen: (tab: BrowserTab) => void;
}) {
  return (
    <li>
      <button
        className="flex w-full min-w-0 items-center gap-3 rounded-lg border border-border bg-card px-3 py-2 text-left transition-colors hover:border-border-strong hover:bg-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:min-h-11"
        onClick={() => onOpen(tab)}
        type="button"
      >
        <GlobeIcon aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="truncate text-sm font-medium">
            {tab.title === "" ? browserText("untitled") : tab.title}
          </span>
          <span className="truncate font-mono text-xs text-muted-foreground">{tab.url}</span>
        </span>
        {tab.held ? <Badge variant="warn">{browserText("heldByYou")}</Badge> : null}
      </button>
    </li>
  );
}

/** What the page says in place of its list, null when there are tabs to list. */
function emptyOf(state: BrowserState, session: string | null, onShowAll: () => void) {
  if (!state.enabled) {
    return (
      <TableEmpty
        description={browserText.rich("noBrowserHint", {
          // i18n-ignore: a host setting's key
          code: () => <Code>browser.socket</Code>,
        })}
        icon={<GlobeIcon />}
        title={browserText("noBrowser")}
      />
    );
  }
  if (!state.up) {
    return (
      <TableEmpty
        description={browserText("notAnsweringHint")}
        icon={<TriangleAlertIcon />}
        title={browserText("notAnswering")}
      />
    );
  }
  if (state.tabs.length === 0) {
    return (
      <TableEmpty
        description={browserText("noTabsHint")}
        icon={<GlobeIcon />}
        title={browserText("noTabs")}
      />
    );
  }
  if (session !== null && !state.tabs.some((tab) => tab.owner === session)) {
    return (
      <TableEmpty
        action={
          <Button onClick={onShowAll} size="sm" variant="outline">
            {browserText("showEvery")}
          </Button>
        }
        description={browserText("noTabsForHint")}
        icon={<GlobeIcon />}
        title={browserText("noTabsFor", { session })}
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
  onShowAll,
}: {
  readonly state: BrowserState;
  readonly session?: string | null;
  readonly onOpen: (tab: BrowserTab) => void;
  /** Drops the session filter. */
  readonly onShowAll: () => void;
}) {
  const empty = emptyOf(state, session, onShowAll);
  const groups = groupByOwner(state.tabs).filter(
    (group) => session === null || group.session === session,
  );
  return (
    <div className="flex min-h-full flex-col gap-4">
      <PageHeader
        title={session === null ? browserText("browser") : browserText("browserOf", { session })}
      />
      {empty ?? (
        <div className="flex flex-col gap-5">
          {session === null ? null : (
            <Button className="w-fit" onClick={onShowAll} size="sm" variant="ghost">
              {browserText("showEvery")}
            </Button>
          )}
          {groups.map((group) => (
            <section
              aria-label={
                group.session === null
                  ? browserText("openedByYou")
                  : browserText("drivenBy", { session: group.session })
              }
              className="flex flex-col gap-2"
              key={group.session ?? ""}
            >
              <h2 className="text-xs font-medium text-muted-foreground">
                {group.session ?? browserText("openedByYou")}
              </h2>
              <ul className="flex flex-col gap-2">
                {group.tabs.map((tab) => (
                  <TabRow key={tab.id} onOpen={onOpen} tab={tab} />
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </div>
  );
}
