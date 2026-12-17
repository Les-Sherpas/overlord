/**
 * A part's history and a rule's, opened in place in the part's editor: every save that changed it, newest first, with
 * who made it, when, its note and what it changed; the diff between a save and now; Restore to that save; and, for a
 * shipped part or rule the workspace edited, Reset to shipped. Restoring and resetting take the same preview and
 * confirm as any change (`useChangeFlow`), so a shared part's confirm names every role and session it reaches.
 */
import type { PartV1, Profile, RevisionV1, RuleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useRevisions } from "@overlord/api/prompts/roles";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import {
  byText,
  type DiffLine,
  differs,
  docOfPart,
  foldDiff,
  type HistoryEntry,
  lineDiff,
  partHistory,
  partText,
  resetRuleWords,
  resetWords,
  restoreRuleWords,
  restoreWords,
  ruleHistory,
  ruleOf,
  ruleText,
} from "@overlord/core/prompts/history";
import { agoOrDay, fullDateTime, msOf } from "@overlord/core/time";
import { cn } from "cn";
import { useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useChangeFlow } from "./ChangeFlow";
import { partHistoryText } from "./PartHistory.i18n";

/** A diff of two texts, its kept lines folded away from the changes; "Same as now" when they do not differ. */
function DiffView({
  lines,
  label,
}: {
  readonly lines: readonly DiffLine[];
  readonly label: string;
}) {
  if (!differs(lines)) {
    return <p className="text-muted-foreground text-xs">{partHistoryText("sameAsNow")}</p>;
  }
  return (
    <section
      aria-label={label}
      className="max-h-96 overflow-auto rounded-md border bg-muted/40 py-1 font-mono text-xs leading-relaxed"
    >
      {foldDiff(lines).map((row, at) =>
        row.kind === "gap" ? (
          // A diff's rows have no identity but their place in it.
          // biome-ignore lint/suspicious/noArrayIndexKey: see above
          <div className="px-2 text-2xs text-muted-foreground tabular-nums" key={at}>
            {partHistoryText("unchanged", { n: row.count })}
          </div>
        ) : (
          <div
            className={cn(
              "flex gap-2 whitespace-pre-wrap px-2",
              row.kind === "added" && "bg-primary/10",
              row.kind === "removed" && "bg-muted text-muted-foreground",
            )}
            data-diff={row.kind}
            // biome-ignore lint/suspicious/noArrayIndexKey: see above
            key={at}
          >
            <span aria-hidden="true" className="w-3 shrink-0 select-none text-muted-foreground">
              {row.kind === "added" ? "+" : row.kind === "removed" ? "−" : ""}
            </span>
            <span className="min-w-0 flex-1">
              {row.kind === "same" ? null : (
                <span className="sr-only">
                  {partHistoryText(row.kind === "added" ? "nowPrefix" : "thenPrefix")}
                </span>
              )}
              {row.text === "" ? "\u00a0" : row.text}
            </span>
          </div>
        ),
      )}
    </section>
  );
}

/** When a save was made, short (`2h ago`, `30 Oct`), its full date on hover. */
function SavedAt({ ts }: { readonly ts: number }) {
  const ms = msOf(ts);
  const now = useNowEvery(AGE_STEP_MS);
  return (
    <time className="tabular-nums" dateTime={new Date(ms).toISOString()} title={fullDateTime(ms)}>
      {agoOrDay(ms, now)}
    </time>
  );
}

/** The saves of a history, each a button that shows its diff below the list. */
function EntryList({
  label,
  entries,
  picked,
  onPick,
}: {
  readonly label: string;
  readonly entries: readonly HistoryEntry[];
  readonly picked: number | null;
  readonly onPick: (rev: number) => void;
}) {
  return (
    <ul aria-label={label} className="flex max-h-72 flex-col overflow-y-auto rounded-md border">
      {entries.map(({ revision, change, newest }) => {
        const current = revision.rev === picked;
        return (
          <li className="border-b last:border-b-0" key={revision.rev}>
            <button
              aria-pressed={current}
              className={cn(
                "flex w-full flex-col items-start gap-0.5 px-3 py-2 text-left outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11",
                current &&
                  "bg-sidebar-accent shadow-[inset_2px_0_0_var(--primary)] hover:bg-sidebar-accent",
              )}
              onClick={() => onPick(revision.rev)}
              type="button"
            >
              <span className="flex flex-wrap items-baseline gap-x-2 text-xs">
                <span className="font-medium tabular-nums">
                  {partHistoryText("revision", { rev: revision.rev })}
                </span>
                {newest ? <Badge variant="outline">{partHistoryText("current")}</Badge> : null}
                <span className="text-muted-foreground">
                  {partHistoryText.rich("byAt", {
                    at: <SavedAt ts={revision.ts} />,
                    by: byText(revision.by),
                  })}
                </span>
              </span>
              {revision.note === null || revision.note === "" ? null : (
                <span className="text-pretty text-sm">{revision.note}</span>
              )}
              <span className="text-2xs text-muted-foreground">{change}</span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/** The save a history shows first: the one before now, which is what a restore usually goes back to. */
function firstPicked(entries: readonly HistoryEntry[]): number | null {
  return (entries[1] ?? entries[0])?.revision.rev ?? null;
}

/** What a history's reads leave to draw: the saves, or why there are none yet. */
function useHistoryRead(project: string, id: string) {
  const read = useRevisions(project, id, true);
  const failed = read.isError ? (
    <p className="text-muted-foreground text-sm">
      {partHistoryText("notRead", { error: messageOf(read.error) })}
    </p>
  ) : null;
  const reading =
    read.data === undefined && !read.isError ? (
      <p className="text-muted-foreground text-sm">{partHistoryText("readingHistory")}</p>
    ) : null;
  return { failed, reading, revisions: read.data?.revisions };
}

/** The bar above an opened part's text: its revision, and History, which opens the part's history in place. */
export function PartHistoryBar({
  project,
  part,
  titles,
}: {
  readonly project: string;
  readonly part: PartV1;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
}) {
  const [open, setOpen] = useState(false);
  return (
    <div className="flex flex-col divide-y">
      <div className="flex items-center gap-2 px-4 py-1.5">
        <span className="text-muted-foreground text-xs tabular-nums">
          {partHistoryText("revision", { rev: part.part.revision })}
        </span>
        <Button
          aria-expanded={open}
          aria-label={partHistoryText("historyLabel", { title: part.part.title })}
          className="ml-auto"
          onClick={() => setOpen(!open)}
          size="sm"
          variant="ghost"
        >
          {partHistoryText("history")}
        </Button>
      </div>
      {open ? <PartHistory part={part} project={project} titles={titles} /> : null}
    </div>
  );
}

/**
 * Part `part`'s history: its saves, the diff of the one picked against now, Restore to it, and Reset to shipped for a
 * shipped part the workspace edited.
 */
function PartHistory({
  project,
  part,
  titles,
}: {
  readonly project: string;
  readonly part: PartV1;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
}) {
  const summary = part.part;
  const [picked, setPicked] = useState<number | null>(null);
  const flow = useChangeFlow({ onSaved: () => setPicked(null), project, titles });
  const { failed, reading, revisions } = useHistoryRead(project, summary.id);
  const reset =
    summary.owner === "repo" && summary.edited ? (
      <Button
        disabled={flow.busy}
        onClick={() =>
          flow.start({ change: { op: "reset" }, on: "part", part: summary.id }, (p) =>
            resetWords(summary.title, p.blast.confirm.roles.length),
          )
        }
        size="sm"
        variant="outline"
      >
        {partHistoryText("resetShipped")}
      </Button>
    ) : null;
  const entries = revisions === undefined ? [] : partHistory(revisions);
  const shown = picked ?? firstPicked(entries);
  const entry = entries.find((e) => e.revision.rev === shown);
  return (
    <section
      aria-label={partHistoryText("historyOf", { title: summary.title })}
      className="flex flex-col gap-3 px-4 py-3"
    >
      <div className="flex flex-wrap items-center gap-2">
        <h4 className="font-medium text-sm">{partHistoryText("history")}</h4>
        {entries.length === 0 ? null : (
          <span className="text-muted-foreground text-xs tabular-nums">
            {partHistoryText("saves", { n: entries.length })}
          </span>
        )}
        <span className="ml-auto">{reset}</span>
      </div>
      {failed}
      {reading}
      {revisions !== undefined && entries.length === 0 ? (
        <p className="text-muted-foreground text-sm">{partHistoryText("noSave")}</p>
      ) : null}
      {entries.length === 0 ? null : (
        <EntryList
          entries={entries}
          label={partHistoryText("savesOf", { title: summary.title })}
          onPick={setPicked}
          picked={shown}
        />
      )}
      {entry === undefined ? null : (
        <PickedSave
          diff={lineDiff(partText(entry.revision), partText(docOfPart(part)))}
          newest={entry.newest}
          onRestore={() =>
            flow.start(
              { change: { op: "restore", rev: entry.revision.rev }, on: "part", part: summary.id },
              (p) => restoreWords(summary.title, entry.revision.rev, p.blast.confirm.roles.length),
            )
          }
          restoring={flow.busy}
          revision={entry.revision}
        />
      )}
      {flow.problem}
      {flow.dialog}
    </section>
  );
}

/** The save picked in a history: its diff against now and Restore, which the newest save, now itself, has not. */
function PickedSave({
  revision,
  newest,
  diff,
  restoring,
  onRestore,
}: {
  readonly revision: RevisionV1;
  readonly newest: boolean;
  readonly diff: readonly DiffLine[];
  readonly restoring: boolean;
  readonly onRestore: () => void;
}) {
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <p className="text-muted-foreground text-xs">
          {newest
            ? partHistoryText("isNow", { rev: revision.rev })
            : partHistoryText.rich("againstNowLegend", {
                minus: () => <span aria-hidden="true">−</span>,
                plus: () => <span aria-hidden="true">+</span>,
                rev: revision.rev,
              })}
        </p>
        {newest || !differs(diff) ? null : (
          <Button className="ml-auto" disabled={restoring} onClick={onRestore} size="sm">
            {partHistoryText("restoreRevision", { rev: revision.rev })}
          </Button>
        )}
      </div>
      {newest ? null : (
        <DiffView label={partHistoryText("againstNow", { rev: revision.rev })} lines={diff} />
      )}
    </div>
  );
}

/**
 * Rule `rule`'s history, in its part `part`: the saves that changed it, the diff of the one picked against the rule now,
 * Restore of the rule alone to it, and Reset to shipped for a shipped rule the workspace edited.
 */
export function RuleHistory({
  project,
  part,
  rule,
  titles,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly rule: RuleV1;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
}) {
  const [picked, setPicked] = useState<number | null>(null);
  const flow = useChangeFlow({ onSaved: () => setPicked(null), project, titles });
  const { failed, reading, revisions } = useHistoryRead(project, part.id);
  const entries = revisions === undefined ? [] : ruleHistory(revisions, rule.id);
  const shown = picked ?? entries[0]?.revision.rev ?? null;
  const entry = entries.find((e) => e.revision.rev === shown);
  return (
    <section
      aria-label={partHistoryText("historyOfRule", { rule: rule.id })}
      className="flex flex-col gap-2 rounded-md border bg-muted/20 px-3 py-2"
    >
      <div className="flex flex-wrap items-center gap-2">
        <h5 className="font-medium text-xs">{partHistoryText("historyOf", { title: rule.id })}</h5>
        {rule.origin === "repo" && rule.edited ? (
          <Button
            className="ml-auto"
            disabled={flow.busy}
            onClick={() =>
              flow.start(
                { change: { op: "deleteRule", rule: rule.id }, on: "part", part: part.id },
                (p) => resetRuleWords(rule.id, part.title, p.blast.confirm.roles.length),
              )
            }
            size="sm"
            variant="outline"
          >
            {partHistoryText("resetShipped")}
          </Button>
        ) : null}
      </div>
      {failed}
      {reading}
      {entries.length === 0 ? null : (
        <EntryList
          entries={entries}
          label={partHistoryText("savesOfRule", { rule: rule.id })}
          onPick={setPicked}
          picked={shown}
        />
      )}
      {entry === undefined ? null : (
        <PickedSave
          diff={lineDiff(ruleText(ruleOf(entry.revision, rule.id)), ruleText(rule))}
          newest={entry.newest}
          onRestore={() =>
            flow.start(
              {
                change: { op: "restoreRule", rev: entry.revision.rev, rule: rule.id },
                on: "part",
                part: part.id,
              },
              (p) =>
                restoreRuleWords(
                  rule.id,
                  part.title,
                  entry.revision.rev,
                  p.blast.confirm.roles.length,
                ),
            )
          }
          restoring={flow.busy}
          revision={entry.revision}
        />
      )}
      {flow.problem}
      {flow.dialog}
    </section>
  );
}
