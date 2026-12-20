import type { Vocab } from "@overlord/api/vocab";
import { carriageLine } from "@overlord/core/roles/board";
import {
  ROLE_KINDS,
  type RoleKind,
  type RoleRow,
  trainLine,
  type WatcherFacts,
  type WatcherState,
  watcherStateText,
} from "@overlord/core/roles/rows";
import { ago } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { Tip, Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { StatusBadge } from "@/components/molecules/StatusBadge";
import { type Col, oneOf } from "@/features/table/features";

const DASH = <span className="text-subtle-foreground">—</span>;

/** The Last run filter's words for the values that are not a phase as it reads ("done"): no run is a session's. */
const RUN_WORD: Readonly<Record<string, string>> = {
  "": "never active",
  never: "never run",
  "never ok": "never succeeded",
};

/** A failing watcher's state reads in error's colour, a stale one in warning's, the rest muted. */
const WATCHER_TONE: Record<WatcherState, string> = {
  failing: "text-destructive",
  held: "text-muted-foreground",
  new: "text-muted-foreground",
  ok: "text-muted-foreground",
  stale: "text-warn",
};

/**
 * A watcher's state in its tone, `· off` beside it while the watchers are switched off. Its last error is the state's
 * tooltip on hover, never text wrapped into the row; the row's link carries it as its description for the keyboard and
 * a screen reader, and the ticket's panel it opens shows it in full.
 */
function WatcherStateCell({ watcher }: { readonly watcher: WatcherFacts }) {
  const { enabled, line } = watcher;
  const state = <span className={WATCHER_TONE[line.state]}>{watcherStateText(line.state)}</span>;
  return (
    <span className="whitespace-nowrap">
      {line.error === null ? (
        state
      ) : (
        <Tooltip>
          <TooltipTrigger
            render={
              <span
                className={`${WATCHER_TONE[line.state]} cursor-help underline decoration-dotted underline-offset-2`}
              />
            }
          >
            {watcherStateText(line.state)}
          </TooltipTrigger>
          <TooltipContent className="max-w-sm break-words">{line.error}</TooltipContent>
        </Tooltip>
      )}
      {enabled ? null : <span className="text-subtle-foreground"> · off</span>}
    </span>
  );
}

/** A row's name, and its session's state beside it. */
function NameCell({ row, vocab }: { readonly row: RoleRow; readonly vocab: Vocab }) {
  const { name, session } = row;
  return (
    <span className="inline-flex items-center gap-2">
      <span className="font-medium">{name}</span>
      {session === null ? null : <StatusBadge status={session.status} vocab={vocab} />}
    </span>
  );
}

/** The model a row runs: the watchers', or its session's own or the workspace's. */
function ModelCell({ row, vocab }: { readonly row: RoleRow; readonly vocab: Vocab }) {
  const { session: facts, watcher } = row;
  if (watcher !== null) {
    return (
      <Tip text={watcher.model}>
        <span className="block max-w-64 truncate text-muted-foreground">{watcher.model}</span>
      </Tip>
    );
  }
  if (facts === null) {
    return DASH;
  }
  const workspace = word(vocab, "workspace");
  if (facts.model === null) {
    return <span className="text-subtle-foreground">{`${workspace} default`}</span>;
  }
  return (
    <Tip text={facts.inherited ? `${facts.model} (the ${workspace}'s)` : facts.model}>
      <span className="block max-w-64 truncate text-muted-foreground">
        {facts.model}
        {facts.inherited ? (
          <span className="text-subtle-foreground">{` · ${workspace}`}</span>
        ) : null}
      </span>
    </Tip>
  );
}

/** What a row is doing: a watcher's state, or its session's work and the trains it drives. */
function DoingCell({ row }: { readonly row: RoleRow }) {
  const { session: facts, watcher } = row;
  if (watcher !== null) {
    return <WatcherStateCell watcher={watcher} />;
  }
  if (facts === null) {
    return DASH;
  }
  return (
    <span className="block">
      <span className="text-muted-foreground">{facts.doing}</span>
      {facts.trains.map((train) => (
        <span className="mt-1 block text-xs" key={`train:${train.id}`}>
          <span className={train.stale ? "text-warn" : "text-muted-foreground"}>
            {trainLine(train)}
          </span>
          <span className="block text-subtle-foreground">{train.waiting}</span>
          {facts.carried
            .filter((t) => t.train === train.id)
            .map((t) => (
              <span className="block pl-3 text-subtle-foreground" key={t.slot}>
                {carriageLine(t)}
              </span>
            ))}
        </span>
      ))}
    </span>
  );
}

/** A job's last run and its error, a watcher's last success, or a session's last activity. */
function RunCell({ now, row }: { readonly now: number; readonly row: RoleRow }) {
  const { detail, run, session, watcher } = row;
  if (watcher !== null) {
    const { lastOk } = watcher.line;
    return (
      <span className="whitespace-nowrap text-muted-foreground">
        {lastOk === null ? "never succeeded" : `last ok ${ago(lastOk, now)}`}
      </span>
    );
  }
  if (run === null) {
    const active = session?.active ?? null;
    return active === null ? (
      DASH
    ) : (
      <span className="whitespace-nowrap text-muted-foreground">active {ago(active, now)}</span>
    );
  }
  return (
    <>
      <span
        className={`whitespace-nowrap ${
          run.phase === "error" ? "text-destructive" : "text-muted-foreground"
        }`}
      >
        {run.phase === "never" ? "never run" : `${run.phase} ${ago(run.at, now)}`}
      </span>
      {detail === "" ? null : (
        <span className="mt-1 block max-w-96 text-xs break-words text-destructive">{detail}</span>
      )}
    </>
  );
}

/**
 * The Roles & jobs table's columns: the kind (grouping only), the row's name (a standing session's with its live
 * state; a watcher's ticket title), the source a scout watches, a standing session's or the watchers' model, what it
 * is doing (a watcher: its state, its last error as the state's tooltip), how and when its last run ended (its reason
 * under it, in error's colour; a standing session's last activity; a watcher's last success) and when it comes next.
 */
export function roleColumns({
  now,
  vocab,
}: {
  readonly now: number;
  readonly vocab: Vocab;
}): Col<RoleRow>[] {
  return [
    {
      accessorFn: (r) => r.kind,
      id: "kind",
      meta: {
        groupOnly: true,
        label: "Kind",
        valueLabel: (v) => {
          const kind = ROLE_KINDS.find((k) => k === v) ?? "job";
          return kind === "job" ? "Job" : word(vocab, kind, { sentence: true });
        },
      },
      sortFn: (a, b, id) =>
        ROLE_KINDS.indexOf(a.getValue<RoleKind>(id)) - ROLE_KINDS.indexOf(b.getValue<RoleKind>(id)),
    },
    {
      accessorFn: (r) => r.name,
      cell: ({ row }) => <NameCell row={row.original} vocab={vocab} />,
      enableHiding: false,
      id: "name",
      meta: { label: "Name", primary: true, search: true },
      minSize: 160,
      size: 240,
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.source,
      cell: ({ row }) => {
        const { source } = row.original;
        return source === "" ? DASH : <span className="text-muted-foreground">{source}</span>;
      },
      id: "source",
      // A phone loses the columns but not what a row is: its source reads on the second line under the name, said as
      // what the scout watches. Its alphabet is no order to read the page in, so View's Sort leaves it, the model and
      // what a row is doing to their headers: the page sorts by name, last run or next.
      meta: { aside: true, foldLabel: "watches", headerSortOnly: true, label: "Source" },
      sortFn: "text",
    },
    {
      // A session without a model of its own runs the workspace's: said so, so a phone's line under the name keeps it.
      accessorFn: (r) => {
        if (r.watcher !== null) {
          return r.watcher.model;
        }
        return r.session === null ? "" : (r.session.model ?? `${word(vocab, "workspace")} default`);
      },
      cell: ({ row }) => <ModelCell row={row.original} vocab={vocab} />,
      id: "model",
      meta: {
        aside: true,
        foldLabel: "model",
        from: "md",
        headerSortOnly: true,
        label: "Model",
      },
      sortFn: "text",
    },
    {
      accessorFn: (r) =>
        r.watcher === null ? (r.session?.doing ?? "") : watcherStateText(r.watcher.line.state),
      cell: ({ row }) => <DoingCell row={row.original} />,
      id: "doing",
      meta: { aside: true, headerSortOnly: true, label: "Doing" },
      sortFn: "text",
    },
    {
      accessorFn: (r) => {
        if (r.watcher !== null) {
          return r.watcher.line.lastOk === null ? "never ok" : "last ok";
        }
        if (r.run !== null) {
          return r.run.phase;
        }
        return (r.session?.active ?? null) === null ? "" : "active";
      },
      cell: ({ row }) => <RunCell now={now} row={row.original} />,
      filterFn: oneOf,
      id: "run",
      meta: {
        aside: true,
        filter: true,
        // A run that ended says so on a phone's second line; one under way or never run, a session's last activity
        // and a watcher's last success say what they are on their own.
        foldLabel: (r: RoleRow) =>
          r.run === null || r.run.phase === "never" || r.run.phase === "running" ? "" : "last run",
        label: "Last run",
        valueLabel: (v) => RUN_WORD[v] ?? v,
      },
      sortFn: "text",
    },
    {
      accessorFn: (r) => r.next ?? undefined,
      cell: ({ getValue }) => {
        const at = getValue();
        return (
          <span className="text-xs text-muted-foreground tabular-nums">
            {typeof at === "number" ? ago(at, now) : "—"}
          </span>
        );
      },
      id: "next",
      meta: { aside: true, foldLabel: "next", from: "sm", label: "Next" },
      sortFn: "basic",
      sortUndefined: "last",
    },
  ];
}
