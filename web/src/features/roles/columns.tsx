import type { Vocab } from "@overlord/api/vocab";
import { carriageLine } from "@overlord/core/roles/board";
import {
  ROLE_KINDS,
  type RoleKind,
  type RoleRow,
  trainLine,
  type WatcherLine,
  watcherStateText,
  watchersSummary,
} from "@overlord/core/roles/rows";
import { ago } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { type Col, oneOf } from "@/features/table/features";
import { followInApp, type InAppLink } from "@/lib/links";
import { rolesText } from "./roles.i18n";

const DASH = <span className="text-subtle-foreground">—</span>;

/** The Last run filter's words for the values that are not a phase as it reads ("done"): no run is a session's. */
function runWord(value: string): string {
  switch (value) {
    case "":
      return rolesText("neverActive");
    case "never":
      return rolesText("neverRun");
    case "done":
      return rolesText("phaseDone");
    case "error":
      return rolesText("phaseError");
    case "running":
      return rolesText("phaseRunning");
    default:
      return value;
  }
}

/** A failing watcher's state reads in error's colour, a stale one in warning's, the rest muted. */
const WATCHER_TONE: Record<WatcherLine["state"], string> = {
  failing: "text-destructive",
  held: "text-muted-foreground",
  new: "text-muted-foreground",
  ok: "text-muted-foreground",
  stale: "text-warn",
};

/**
 * One ticket's watcher under the watchers' summary: the line (the ticket, the state, the last success) as one link to
 * the ticket's panel, 44px tall on a touch screen where it is the row's only target, and the last error verbatim under
 * it.
 */
function WatcherLineView({
  line,
  link,
  now,
}: {
  readonly line: WatcherLine;
  readonly link: InAppLink;
  readonly now: number;
}) {
  return (
    <span className="mt-1 block text-xs pointer-coarse:mt-0">
      <a
        className="group/watcher block rounded-sm focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:py-3.5"
        href={link.href}
        onClick={(event) => followInApp(event, link.follow)}
      >
        <span className="text-foreground underline-offset-2 group-hover/watcher:underline">
          {line.title}
        </span>
        <span className={WATCHER_TONE[line.state]}>{` · ${watcherStateText(line.state)}`}</span>
        <span className="text-subtle-foreground">
          {line.lastOk === null
            ? rolesText("neverSucceeded")
            : rolesText("lastOk", { ago: ago(line.lastOk, now) })}
        </span>
      </a>
      {line.error === null ? null : (
        <span className="mt-0.5 block max-w-96 break-words text-destructive">{line.error}</span>
      )}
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
  const { session: facts, watchers } = row;
  if (watchers !== null) {
    return (
      <span className="block max-w-64 truncate text-muted-foreground" title={watchers.model}>
        {watchers.model}
      </span>
    );
  }
  if (facts === null) {
    return DASH;
  }
  const workspace = word(vocab, "workspace");
  if (facts.model === null) {
    return (
      <span className="text-subtle-foreground">{rolesText("workspaceDefault", { workspace })}</span>
    );
  }
  return (
    <span
      className="block max-w-64 truncate text-muted-foreground"
      title={
        facts.inherited
          ? rolesText("watcherInherited", { model: facts.model, workspace })
          : facts.model
      }
    >
      {facts.model}
      {facts.inherited ? <span className="text-subtle-foreground">{` · ${workspace}`}</span> : null}
    </span>
  );
}

/** What a row is doing: the watchers' summary and tickets, or its session's work and the trains it drives. */
function DoingCell({
  now,
  row,
  ticketLink,
  vocab,
}: {
  readonly now: number;
  readonly row: RoleRow;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly vocab: Vocab;
}) {
  const { session: facts, watchers } = row;
  if (watchers !== null) {
    return (
      <span className="block">
        <span className="text-muted-foreground">{watchersSummary(watchers, vocab, now)}</span>
        {watchers.lines.map((line) => (
          <WatcherLineView key={line.slug} line={line} link={ticketLink(line.slug)} now={now} />
        ))}
      </span>
    );
  }
  if (facts === null) {
    return DASH;
  }
  return (
    <span className="block">
      <span className="text-muted-foreground">{facts.doing}</span>
      {facts.trains.map((train) => (
        <span className="mt-1 block text-xs" key={train.id}>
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

/** A job's last run and its error, or a session's last activity. */
function RunCell({ now, row }: { readonly now: number; readonly row: RoleRow }) {
  const { detail, run, session } = row;
  if (run === null) {
    const active = session?.active ?? null;
    return active === null ? (
      DASH
    ) : (
      <span className="whitespace-nowrap text-muted-foreground">
        {rolesText("active", { ago: ago(active, now) })}
      </span>
    );
  }
  return (
    <>
      <span
        className={`whitespace-nowrap ${
          run.phase === "error" ? "text-destructive" : "text-muted-foreground"
        }`}
      >
        {run.phase === "never"
          ? rolesText("neverRun")
          : `${runWord(run.phase)} ${ago(run.at, now)}`}
      </span>
      {detail === "" ? null : (
        <span className="mt-1 block max-w-96 text-xs break-words text-destructive">{detail}</span>
      )}
    </>
  );
}

/**
 * The Roles & jobs table's columns: the kind (grouping only), the row's name (a standing session's with its live
 * state), the source a scout watches, a standing session's or the watchers' model and what it is doing (the watchers:
 * their summary, then one line per ticket, each opening its ticket), how and when its last run ended (its reason under
 * it, in error's colour; a standing session's last activity) and when it comes next.
 */
export function roleColumns({
  now,
  vocab,
  ticketLink,
}: {
  readonly now: number;
  readonly vocab: Vocab;
  readonly ticketLink: (slug: string) => InAppLink;
}): Col<RoleRow>[] {
  return [
    {
      accessorFn: (r) => r.kind,
      id: "kind",
      meta: {
        groupOnly: true,
        label: rolesText("kind"),
        valueLabel: (v) => {
          const kind = ROLE_KINDS.find((k) => k === v) ?? "job";
          return kind === "job" ? rolesText("job") : word(vocab, kind, { sentence: true });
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
      meta: { label: rolesText("name"), primary: true, search: true },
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
      meta: {
        aside: true,
        foldLabel: rolesText("foldWatches"),
        headerSortOnly: true,
        label: rolesText("source"),
      },
      sortFn: "text",
    },
    {
      // A session without a model of its own runs the workspace's: said so, so a phone's line under the name keeps it.
      accessorFn: (r) => {
        if (r.watchers !== null) {
          return r.watchers.model;
        }
        return r.session === null
          ? ""
          : (r.session.model ??
              rolesText("workspaceDefault", { workspace: word(vocab, "workspace") }));
      },
      cell: ({ row }) => <ModelCell row={row.original} vocab={vocab} />,
      id: "model",
      meta: {
        aside: true,
        foldLabel: rolesText("foldModel"),
        from: "md",
        headerSortOnly: true,
        label: rolesText("model"),
      },
      sortFn: "text",
    },
    {
      accessorFn: (r) =>
        r.watchers === null ? (r.session?.doing ?? "") : watchersSummary(r.watchers, vocab, now),
      cell: ({ row }) => (
        <DoingCell now={now} row={row.original} ticketLink={ticketLink} vocab={vocab} />
      ),
      id: "doing",
      meta: { aside: true, headerSortOnly: true, label: rolesText("doing") },
      sortFn: "text",
    },
    {
      accessorFn: (r) => {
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
        // A run that ended says so on a phone's second line; one under way or never run, and a session's last
        // activity, say what they are on their own.
        foldLabel: (r: RoleRow) =>
          r.run === null || r.run.phase === "never" || r.run.phase === "running"
            ? ""
            : rolesText("foldLastRun"),
        label: rolesText("lastRun"),
        valueLabel: runWord,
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
      meta: { aside: true, foldLabel: rolesText("foldNext"), from: "sm", label: rolesText("next") },
      sortFn: "basic",
      sortUndefined: "last",
    },
  ];
}
