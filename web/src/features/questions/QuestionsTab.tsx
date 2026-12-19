import { snapshotQuery } from "@overlord/api/snapshot";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import type { PanelLink } from "@overlord/core/panel/context";
import { useQuestionsWaiting } from "@overlord/core/questions/useQuestionsWaiting";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { useRouter } from "@tanstack/react-router";
import { useMemo } from "react";
import { useDock } from "@/features/dock/DockProvider";
import { ReaderPush } from "@/features/readers/ReaderPush";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import { plural } from "@/lib/plural";
import { questionReaderView } from "./QuestionReader";
import { QuestionRow } from "./QuestionRow";
import { QUESTION_GROUPS, type QuestionEntry, questionEntries } from "./questionEntries";
import { useHeldAnswers } from "./useHeldAnswers";

/** The list's head facts: "5 asks · 1 approval"; either half left out at none. */
function headlineOf(asks: number, approvals: number, askWord: string): string {
  return [
    asks === 0 ? null : `${asks} ${askWord}`,
    approvals === 0 ? null : `${approvals} ${plural(approvals, "approval", "approvals")}`,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");
}

/**
 * The Questions dock tab's body: what waits on the owner (every open ask, then every approval, oldest first) as the push
 * frame's list, one row each, and the reader of one at the dock's reading width. Asks and approvals are answered
 * nowhere else: a plain choice in its row, anything else in the reader's form or buttons, every answer held 5 s with an
 * Undo (`holdAnswer`). An entry answered elsewhere while open stays readable, locked, under the frame's banner. Reads
 * the dock's workspace and main session; takes no props.
 */
export function QuestionsTab() {
  const { main, project } = useDock();
  const router = useRouter();
  const now = useNowEvery(AGE_STEP_MS);
  const waiting = useQuestionsWaiting(project, main);
  const panel = useQuery(snapshotQuery(project)).data;
  const answers = useHeldAnswers(project);
  const entries = useMemo<readonly QuestionEntry[]>(
    () => (waiting === null ? [] : questionEntries({ main, now, vocab: waiting.vocab, waiting })),
    [waiting, main, now],
  );
  if (waiting === null || panel === undefined) {
    return null;
  }
  const context = { answers, now, project };
  return (
    <WorkspacePage
      asks={panel.asks}
      hrefOf={(link: PanelLink) => router.buildLocation(link).href}
      open={(link: PanelLink) => void router.navigate(link)}
      project={project}
      vocab={waiting.vocab}
    >
      <ReaderPush<QuestionEntry>
        entries={entries}
        goneText={(entry) =>
          entry.kind === "ask"
            ? "Answered elsewhere. Nothing you entered here was sent."
            : "Decided elsewhere. Nothing you entered here was sent."
        }
        groups={QUESTION_GROUPS}
        headline={headlineOf(
          waiting.asks.length,
          waiting.users.length + waiting.nodes.length,
          word(waiting.vocab, "ask", { count: waiting.asks.length }),
        )}
        noun="Question"
        renderReader={(entry, controls) => questionReaderView(entry, controls, context)}
        renderRow={(entry) => (
          <QuestionRow answers={answers} entry={entry} now={now} project={project} />
        )}
        tab="questions"
        title="Questions"
      />
    </WorkspacePage>
  );
}
