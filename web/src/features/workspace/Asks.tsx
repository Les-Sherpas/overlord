import type { AskJson } from "@overlord/api/client/types.gen";
import { askSummary } from "@overlord/core/asks/parseForm";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { Section } from "@/components/panel/Section";
import { SessionLink } from "@/components/panel/SessionLink";
import { Button } from "@/components/ui/button";
import { usePageKeys, useSingleKeys } from "@/lib/keys";
import { workspaceText } from "./workspace.i18n";

/** The key that opens the oldest ask from anywhere on the page. */
const ANSWER_KEY = "a";
const ANSWER_HINT_ID = "panel-answer-key";

/**
 * The `ask` forms waiting on the user, oldest first, each answered in the ask dialog: their own queue, so the section sits on
 * the accent fill and the oldest ask's Answer is the page's one filled button; A opens it from anywhere on the page
 * while the owner keeps one-key shortcuts on. `shortcut` says whether that button names the key (a phone has no use
 * for it); it never does once the shortcuts are off. `taskOf` names the task an asking session runs, set beside its
 * name ("Ann (Fix the login redirect)"), since the Tasks table names tasks, never sessions: cut to its line beside a
 * pointer that can hover; on a phone or a touch screen, which has no other way to read it, on its own line under the
 * session and its age, wrapped and read in full.
 */
export function Asks({
  asks,
  shortcut: named,
  taskOf,
}: {
  readonly asks: readonly AskJson[];
  readonly shortcut: boolean;
  readonly taskOf?: (session: string) => string | null;
}) {
  const { answer } = usePanel();
  const keysOn = useSingleKeys();
  const shortcut = named && keysOn;
  const now = useNowEvery(AGE_STEP_MS);
  usePageKeys(ANSWER_KEY, (event) => {
    const oldest = asks[0];
    if (oldest !== undefined) {
      event.preventDefault();
      answer(oldest);
    }
  });
  if (asks.length === 0) {
    return null;
  }
  return (
    <Section anchor="panel-asks" count={asks.length} title={workspaceText("asks")} tone="accent">
      <ul className="flex flex-col divide-y divide-accent-border text-sm">
        {asks.map((ask, i) => {
          const summary = askSummary(ask.html);
          const oldest = i === 0;
          const task = taskOf?.(ask.session) ?? null;
          const variant = oldest ? "default" : "outline";
          return (
            <li className="flex items-center gap-3 py-2" key={ask.id}>
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <div className="flex min-w-0 items-baseline gap-x-2 max-md:flex-wrap pointer-coarse:flex-wrap">
                  <SessionLink
                    className="inline-flex min-h-6 shrink-0 items-center font-medium hover:underline pointer-coarse:min-h-11 pointer-coarse:min-w-11"
                    session={ask.session}
                  >
                    {ask.session}
                  </SessionLink>
                  {task === null ? null : (
                    <span className="min-w-0 truncate [overflow-wrap:anywhere] max-md:order-last max-md:basis-full max-md:whitespace-normal pointer-coarse:order-last pointer-coarse:basis-full pointer-coarse:whitespace-normal">
                      ({task})
                    </span>
                  )}
                  <span className="shrink-0 text-xs text-muted-foreground tabular-nums">
                    {agoPast(ask.created, now)}
                  </span>
                </div>
                <span className="line-clamp-2 break-words text-muted-foreground">{summary}</span>
              </div>
              <Button
                aria-describedby={oldest && shortcut ? ANSWER_HINT_ID : undefined}
                aria-keyshortcuts={oldest && shortcut ? ANSWER_KEY.toUpperCase() : undefined}
                aria-label={
                  task === null
                    ? workspaceText("answerSession", { session: ask.session })
                    : workspaceText("answerSessionTask", { session: ask.session, task })
                }
                className="pointer-coarse:h-11"
                onClick={() => answer(ask)}
                size="sm"
                title={oldest && shortcut ? workspaceText("answerOldest") : undefined}
                variant={variant}
              >
                {workspaceText("answer")}
              </Button>
            </li>
          );
        })}
      </ul>
      {shortcut ? (
        <p className="sr-only" id={ANSWER_HINT_ID}>
          {workspaceText("oldestHint")}
        </p>
      ) : null}
    </Section>
  );
}
