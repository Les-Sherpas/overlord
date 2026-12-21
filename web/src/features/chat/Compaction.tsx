import type { TranscriptEntry } from "@overlord/api/events";
import {
  type CompactionOutcome,
  methodLabel,
  outcomeLabel,
  reasonLabel,
  tokens,
} from "@overlord/core/chat/compaction";
import { useNow } from "@overlord/core/now";
import { type ContextReading, useContextReading } from "@overlord/core/usage/useContextReading";
import { cn } from "cn";
import { CircleSlashIcon, CircleXIcon, ShrinkIcon } from "lucide-react";
import { memo, type ReactNode } from "react";
import { Spinner } from "@/components/atoms/Spinner";
import { When } from "@/components/atoms/When";
import { CONTEXT_CLASS } from "@/features/usage/ContextMeter";
import { EVENT_PROSE, EventLine } from "./EventLine";

/** What a compaction entry draws from: its `compaction` field, which every `compaction` entry carries. */
type Compaction = NonNullable<TranscriptEntry["compaction"]>;

/**
 * A compaction of the session's context, as the divider the agent's own UI draws: which method ran, why, and what it
 * left. Running, a spinner, the context pressure and the elapsed time; done, the tokens before → after; cancelled,
 * skipped or failed, its reason in the danger tone — a compacted, aborted or failed pass is never silent. Open, the
 * summary it wrote and its dead-end warning.
 *
 * A running pass and an ended one draw from separate components: only the running one reads the clock, so a page of
 * finished passes never re-renders every second.
 */
export const CompactionRow = memo(function CompactionRow({
  entry,
  project,
  session,
}: {
  readonly entry: TranscriptEntry;
  readonly project: string;
  readonly session: string;
}) {
  const compaction = entry.compaction;
  if (compaction === undefined) {
    return null;
  }
  const shared = {
    compaction,
    openKey: entry.key ?? entry.id ?? undefined,
    time: entry.at == null ? undefined : <When at={entry.at} />,
  };
  // The running row reads the clock from the entry's own time: the wire carries no start, and the stream stamps the
  // `entry` frame with it when the pass began.
  return compaction.outcome === undefined ? (
    <RunningCompaction {...shared} since={entry.at ?? null} project={project} session={session} />
  ) : (
    <EndedCompaction {...shared} outcome={compaction.outcome} />
  );
});

/** The base props both kinds of row share. */
type RowProps = {
  readonly compaction: Compaction;
  readonly openKey: string | undefined;
  readonly time: ReactNode;
};

/** The pass's counts as a line: `123 → 45 tokens`, `123 tokens before`, `45 tokens after`, or nothing. */
function amounts(before: number | null, after: number | null): string | null {
  if (before !== null && after !== null) {
    return `${tokens(before)} → ${tokens(after)} tokens`;
  }
  if (before !== null) {
    return `${tokens(before)} tokens before`;
  }
  return after === null ? null : `${tokens(after)} tokens after`;
}

/** Why the pass ran and what it moved, as the row's one-line detail. */
function detailOf(compaction: Compaction): string | undefined {
  const detail = [
    reasonLabel(compaction.reason ?? null),
    compaction.mode == null ? null : `/compact ${compaction.mode}`,
    amounts(compaction.tokens_before ?? null, compaction.tokens_after ?? null),
  ]
    .filter((part): part is string => part !== null && part !== "")
    .join(" · ");
  return detail === "" ? undefined : detail;
}

/**
 * A pass running now. omp reports neither a progress nor a phase of the running pass, so this row shows the honest
 * signals: the state, the elapsed time since the start event (unknown, and so absent, for a page that joined
 * mid-pass), and the session's context share. The share is of the window used now, never a completeness.
 */
function RunningCompaction({
  compaction,
  openKey,
  project,
  session,
  since,
  time,
}: RowProps & {
  readonly project: string;
  readonly session: string;
  /** When the pass started, epoch ms; null for one this page never saw start. */
  readonly since: number | null;
}) {
  const reading = useContextReading(session, project);
  const now = useNow();
  return (
    // No body while it runs: there is no outcome and no summary yet, and a body would open to the "compacted" prose
    // before the pass committed. The row is the line, the spinner, the context share and the elapsed time.
    <EventLine
      detail={detailOf(compaction)}
      icon={<Spinner />}
      lead="Compacting the conversation"
      openKey={openKey}
      status={<RunningSignals reading={reading} since={since} now={now} />}
      time={time}
      title={detailOf(compaction)}
    />
  );
}

/** The live signals that end a running row: the context share and the elapsed time. */
function RunningSignals({
  reading,
  since,
  now,
}: {
  readonly reading: ContextReading | null;
  /** When the pass started, epoch ms; null for one this page never saw start. */
  readonly since: number | null;
  readonly now: number;
}) {
  return (
    <>
      {reading === null ? (
        <span>running</span>
      ) : (
        <span className={cn("tabular-nums font-semibold", CONTEXT_CLASS[reading.tone])}>
          context {reading.percent}% used
        </span>
      )}
      {since === null ? null : (
        <span className="tabular-nums">{Math.max(0, Math.round((now - since) / 1000))}s</span>
      )}
    </>
  );
}

/** An ended pass: the method on the line, its outcome as the status word, its failure in the danger tone. */
function EndedCompaction({
  compaction,
  openKey,
  outcome,
  time,
}: RowProps & { readonly outcome: Exclude<CompactionOutcome, "running"> }) {
  const tone = TONE[outcome];
  const detail = detailOf(compaction);
  return (
    <EventLine
      body={<CompactionBody compaction={compaction} />}
      className={cn(tone.danger && "text-destructive")}
      defaultOpen={tone.danger}
      detail={detail}
      icon={
        tone.danger ? <CircleXIcon /> : outcome === "skipped" ? <CircleSlashIcon /> : <ShrinkIcon />
      }
      lead={methodLabel(compaction.method ?? null)}
      openKey={openKey}
      status={tone.label === "" ? undefined : <span>{tone.label}</span>}
      time={time}
      title={detail}
    />
  );
}

/** An ended pass's outcome as the row draws it: its status word, and whether it is a failure. */
const TONE: Readonly<
  Record<Exclude<CompactionOutcome, "running">, { label: string; danger: boolean }>
> = {
  aborted: { danger: true, label: "cancelled" },
  done: { danger: false, label: "" },
  failed: { danger: true, label: "failed" },
  skipped: { danger: false, label: "skipped" },
};

/** The row's body: the failure or warning, and the summary it wrote. */
function CompactionBody({ compaction }: { readonly compaction: Compaction }) {
  const outcome = outcomeLabel(compaction.outcome ?? "done");
  const summary = compaction.summary;
  return (
    <div className="flex flex-col gap-2">
      {compaction.error == null ? null : (
        <p className={cn(EVENT_PROSE, "text-destructive")}>{compaction.error}</p>
      )}
      {compaction.warning == null ? null : (
        <p className={cn(EVENT_PROSE, "text-warn")}>{compaction.warning}</p>
      )}
      {summary == null || summary === "" ? (
        <p className="text-(length:--chat-meta) text-muted-foreground">
          {outcome === "done"
            ? "Compacted. The summary is in the session file."
            : `Compaction ${outcome}.`}
        </p>
      ) : (
        <p className={EVENT_PROSE}>{summary}</p>
      )}
      {compaction.will_retry ? (
        <p className="text-(length:--chat-meta) text-muted-foreground">
          The agent will retry the turn this interrupted.
        </p>
      ) : null}
    </div>
  );
}
