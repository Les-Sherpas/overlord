import type { BlockerJson } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { snapshotQuery } from "@overlord/api/snapshot";
import {
  ALLOW_SCOPES,
  allowBlocker,
  byHandLabel,
  clearBlocker,
  clearsLabel,
  kindLabel,
  providerIncidentRemedy,
} from "@overlord/core/blockers/blockers";
import type { DashboardItem } from "@overlord/core/dashboard/items";
import { sessionLink, ticketLink, usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { ChevronDownIcon, MessageSquareIcon } from "lucide-react";
import { Button, buttonVariants } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { Tip } from "@/components/atoms/Tooltip";
import { CiteItem } from "@/features/dashboard/CiteItem";
import { holdAnswer } from "@/features/readers/heldAnswers";
import { AskMain } from "@/features/workspace/Alerts";
import { followInApp } from "@/lib/links";
import { postNotice } from "@/lib/notify";

/** The lines of the card's own words as plain text, for Cite and Copy. */
function citationFacts(blocker: BlockerJson, now: number, clears: string): readonly string[] {
  return [
    `${kindLabel(blocker)} · ${blocker.slug} · since ${agoPast(blocker.raised, now)}`.trim(),
    clears,
  ];
}

/**
 * Holds the answer to card `blocker` for its Undo window, then sends it and refetches the snapshot before the hold lets
 * go, so the card does not flash back into the list between the hold and the refetch.
 */
function useHoldBlocker(project: string, blocker: BlockerJson) {
  const queryClient = useQueryClient();
  return (label: string, send: () => Promise<void>): void =>
    holdAnswer({
      id: blocker.id,
      label,
      send: async () => {
        await send();
        await queryClient.invalidateQueries({ queryKey: snapshotQuery(project).queryKey });
      },
      tab: "blockers",
    });
}

/**
 * Allow once and its menu of the longer passes, for a refused-call card whose rule is on. Each is the user's own
 * approval and the session is told it may retry; the card leaves the list at once and the Undo toast holds the call for
 * `ANSWER_HOLD_MS`.
 */
function AllowButton({
  blocker,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
}) {
  const hold = useHoldBlocker(project, blocker);
  const allow = (scope: (typeof ALLOW_SCOPES)[number]) =>
    hold(`${scope.label}: ${blocker.name}`, () => allowBlocker(project, blocker, scope.scope));
  const [first, ...rest] = ALLOW_SCOPES;
  if (first === undefined) {
    return null;
  }
  return (
    <div className="flex items-center" data-slot="button-group">
      <Button
        aria-label={`${first.label}: ${blocker.prose}`}
        className="rounded-r-none"
        onClick={() => allow(first)}
        variant="outline"
      >
        {first.label}
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <Button
              aria-label={`More ways to allow: ${blocker.prose}`}
              className="rounded-l-none border-l-0"
              size="control"
              iconOnly
              variant="outline"
            />
          }
        >
          <ChevronDownIcon aria-hidden="true" />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="w-64">
          {rest.map((scope) => (
            <DropdownMenuItem
              className={cn("items-start", scope.scope === "forever" && "text-destructive")}
              key={scope.scope}
              onClick={() => allow(scope)}
            >
              <span className="flex flex-col">
                <span>{scope.label}</span>
                {scope.scope === "forever" ? (
                  <span className="text-muted-foreground text-xs">
                    Turns the rule off for every session
                  </span>
                ) : null}
              </span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

/**
 * Clear, or Done for a parked card nothing can watch. A parked card a condition watches clears itself, so it has no
 * button unless its condition does not run. The card leaves the list at once; the Undo toast holds the call.
 */
function ClearButton({
  blocker,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
}) {
  const queryClient = useQueryClient();
  if (blocker.kind === "parked" && !blocker.done_button && blocker.probe?.broken !== true) {
    return null;
  }
  const word = blocker.done_button ? "Done" : "Clear";
  const { id } = blocker;
  const snapshot = snapshotQuery(project);
  return (
    <Button
      aria-label={`${word}: ${blocker.prose}`}
      onClick={() =>
        holdAnswer({
          id,
          label: `${word} ${id}`,
          surviveDockClose: true,
          tab: "blockers",
          undoTitle: "Clear pending",
          send: async () => {
            try {
              await clearBlocker(project, blocker);
            } catch (thrown) {
              const title = `Couldn't clear ${id}`;
              const reason = messageOf(thrown);
              const retry = "Try Clear again; reload the panel if it still fails.";
              postNotice({ area: "Blockers", body: retry, details: reason, kind: "error", title });
              throw new Error(`${title}: ${reason}. ${retry}`, { cause: thrown });
            }
            // Discard any read started before the write, then update both the badge and Open from its acknowledgement.
            await queryClient.cancelQueries(snapshot);
            queryClient.setQueryData(snapshot.queryKey, (data) =>
              data === undefined || !data.blockers.some((card) => card.id === id)
                ? data
                : { ...data, blockers: data.blockers.filter((card) => card.id !== id) },
            );
            void queryClient.invalidateQueries(snapshot);
          },
        })
      }
      variant="destructive"
    >
      {word}
    </Button>
  );
}

/** Open the task's chat, or its panel while it has no session: a real link, so a modified click opens a tab. */
function OpenChat({
  blocker,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
}) {
  const { hrefOf, open } = usePanel();
  const link =
    blocker.session === null
      ? ticketLink(blocker.slug, project)
      : sessionLink(blocker.session, project);
  const name = blocker.session === null ? `Open ${blocker.slug}` : `Open ${blocker.session}'s chat`;
  return (
    <Tip
      text={blocker.session === null ? name : `Open ${blocker.slug} in ${blocker.session}'s chat`}
    >
      <a
        className={buttonVariants({ variant: "outline" })}
        href={hrefOf(link)}
        onClick={(event) => followInApp(event, () => open(link))}
      >
        <MessageSquareIcon aria-hidden="true" />
        {name}
      </a>
    </Tip>
  );
}

/**
 * The pinned action bar: Clear, Allow once ▾ for a refused call whose rule is on, the ask-main remedy of a provider
 * incident (the one primary button, so ⌘↵ asks), Open chat, and Cite at the end.
 */
export function BlockerActions({
  blocker,
  main,
  now,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly main: string | null;
  readonly now: number;
  readonly project: string;
}) {
  const { vocab } = usePanel();
  const remedy = providerIncidentRemedy(blocker);
  const item: DashboardItem = {
    facts: citationFacts(
      blocker,
      now,
      `${blocker.id}: ${clearsLabel(blocker.clears, vocab) ?? byHandLabel(blocker.clears)}`,
    ),
    kind: "card",
    ref: blocker.id,
    title: blocker.prose,
  };
  return (
    <div className="flex w-full flex-wrap items-center gap-2">
      {main === null || remedy === null ? null : <AskMain main={main} primary remedy={remedy} />}
      <ClearButton blocker={blocker} project={project} />
      {blocker.rule?.on === true ? <AllowButton blocker={blocker} project={project} /> : null}
      <OpenChat blocker={blocker} project={project} />
      <span className="ml-auto">
        <CiteItem item={item} />
      </span>
    </div>
  );
}
