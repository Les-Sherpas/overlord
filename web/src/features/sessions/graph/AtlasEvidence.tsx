import type { AtlasBinding, AtlasReadRef, Snapshot, Term } from "@overlord/api/client/types.gen";
import { Button, buttonVariants } from "@/components/atoms/Button";
import { openBlockerAt, openQuestionsAt } from "@/features/dock/readerRequests";
import { followInApp } from "@/lib/links";
import { CiProgress } from "../CiProgress";
import { nodeTitle, PHASE } from "./AtlasMap";
import {
  type AtlasIndex,
  type AtlasNode,
  type AtlasRelationship,
  type AtlasTrace,
  atlasChecks,
  atlasStartGates,
} from "./atlasIndex";

const ANNOTATION = {
  delivery: "Wake delivery",
  target_closed_unsettled: "Target closed; wait record still open",
  unavailable_hold: "Reason unavailable",
  warning: "Recorded warning",
} as const;

const BINDING = {
  blockage: "Recorded hold",
  pending_start: "Shown FIFO gate",
  task_dependency: "Declared dependency",
  ticket_closed_watch: "Closure watch",
} as const;

export type AtlasReaders = {
  readonly workspace: string;
  readonly snapshot: Snapshot;
  readonly captured: Snapshot | undefined;
  readonly stale: boolean;
  readonly hrefOfTicket: (slug: string) => string;
  readonly showTask: (slug: string, anchor: HTMLAnchorElement) => void;
  readonly taskTerm: Term;
};

function readerTask(ref: Extract<AtlasReadRef, { kind: "task" }>, readers: AtlasReaders) {
  return readers.snapshot.table.subjects.find(
    (one) => one.slug === ref.id && one.id === ref.display_id && one.closed === null,
  );
}

function ReaderLink({
  target,
  readers,
  text,
  waiter,
}: {
  readonly target: AtlasReadRef;
  readonly readers: AtlasReaders;
  readonly text?: string | undefined;
  readonly waiter?: string | undefined;
}) {
  const { snapshot, workspace, hrefOfTicket, showTask, stale } = readers;
  if (stale || target.workspace !== workspace || snapshot.table.workspace.key !== workspace)
    return null;
  if (target.kind === "task") {
    const task = readerTask(target, readers);
    if (!task) return null;
    return (
      <a
        className={buttonVariants({
          variant: "link",
          size: "flush",
          className: "pointer-coarse:min-h-11",
        })}
        href={hrefOfTicket(task.slug)}
        data-primary=""
        onClick={(event) => followInApp(event, () => showTask(task.slug, event.currentTarget))}
      >
        {text ?? `Open ${readers.taskTerm.one} ${task.id}`}
      </a>
    );
  }
  if (target.kind === "question") {
    if (!snapshot.asks.some((ask) => ask.id === target.id)) return null;
    return (
      <Button size="flush" variant="link" onClick={() => openQuestionsAt(target.id)}>
        Open question {target.id}
      </Button>
    );
  }
  if (
    !snapshot.blockers.some(
      (blocker) => blocker.id === target.id && (waiter === undefined || blocker.slug === waiter),
    )
  )
    return null;
  return (
    <Button size="flush" variant="link" onClick={() => openBlockerAt(target.id)}>
      Open {target.id}
    </Button>
  );
}

function BindingRecord({
  binding,
  readers,
  waiter,
}: {
  readonly binding: AtlasBinding;
  readonly readers: AtlasReaders;
  readonly waiter: string | undefined;
}) {
  const { condition, phase, outcome, raised_at, read_ref, provenance } = binding;
  const owner = provenance?.owner.kind === "task" ? provenance.owner : undefined;
  const ownerTask =
    owner &&
    owner.workspace === readers.workspace &&
    readers.snapshot.table.workspace.key === readers.workspace
      ? readerTask(owner, readers)
      : undefined;
  // The PR destination must be one on the exact authorized owner record and HTTPS. It is not a graph relation.
  const url =
    ownerTask &&
    provenance?.url.startsWith("https://") &&
    ownerTask.links.some((link) => link.url === provenance.url)
      ? provenance.url
      : undefined;
  const checks = atlasChecks(binding, readers.workspace, readers.captured, readers.snapshot);
  return (
    <li className="space-y-1 py-2 text-sm">
      <p className="font-medium">
        {condition?.label ?? BINDING[binding.kind]} · {PHASE[phase]}
        {outcome ? ` · ${outcome.replaceAll("_", " ")}` : ""}
      </p>
      <div className="flex flex-wrap gap-x-3 gap-y-1 text-xs text-muted-foreground">
        {read_ref && phase !== "dispatching" ? (
          <span>{read_ref.kind === "question" ? `Q${read_ref.id}` : read_ref.id}</span>
        ) : null}
        {condition?.target ? <span className="break-all">{condition.target}</span> : null}
        {condition?.head ? <span className="break-all">Head {condition.head}</span> : null}
        {condition?.horizon ? <span>{condition.horizon}</span> : null}
        {raised_at ? <time dateTime={raised_at}>Raised {raised_at}</time> : null}
      </div>
      <div className="flex flex-wrap gap-3">
        {read_ref && phase !== "dispatching" ? (
          <ReaderLink readers={readers} target={read_ref} waiter={waiter} />
        ) : null}
        {owner && ownerTask && !readers.stale ? (
          <ReaderLink readers={readers} target={owner} text={`PR owner: ${ownerTask.title}`} />
        ) : null}
        {url && !readers.stale ? (
          <a
            className="text-primary underline-offset-4 hover:underline"
            href={url}
            rel="noreferrer"
            target="_blank"
          >
            Open PR
          </a>
        ) : null}
      </div>
      {checks.map(({ kind, checks: sample }) => (
        <CiProgress checks={sample} compact kind={kind} key={kind} />
      ))}
    </li>
  );
}

function Relation({
  relation,
  index,
  readers,
}: {
  readonly relation: AtlasRelationship;
  readonly index: AtlasIndex;
  readonly readers: AtlasReaders;
}) {
  const prerequisite = index.nodes.get(relation.prerequisite);
  const waiter = index.nodes.get(relation.waiter);
  if (!prerequisite || waiter?.kind !== "task") return null;
  return (
    <li className="border-t border-border py-2">
      <p className="text-xs font-semibold">
        {nodeTitle(prerequisite)} → {nodeTitle(waiter)}
      </p>
      <ul className="divide-y divide-border-faint">
        {relation.bindings.map((binding) => (
          <BindingRecord
            binding={binding}
            key={binding.binding_key}
            readers={readers}
            waiter={waiter.record.slug}
          />
        ))}
      </ul>
    </li>
  );
}

export function AtlasEvidence({
  node,
  index,
  trace,
  readers,
  onSelect,
  id,
}: {
  readonly id: string;
  readonly node: AtlasNode;
  readonly index: AtlasIndex;
  readonly trace: AtlasTrace;
  readonly readers: AtlasReaders;
  readonly onSelect: (node: AtlasNode) => void;
}) {
  const gates = atlasStartGates(index, node.key);
  const further = [...trace.downstream].filter((key) => !trace.direct.has(key));
  const lists = [
    [`Direct waiting ${readers.taskTerm.many}`, [...trace.direct]],
    ["Further downstream", further],
    ["Upstream prerequisites", [...trace.upstream]],
    ["Direct start gates", gates],
  ] as const;
  const hasDiagnostics =
    trace.diagnostics.cycles.length > 0 ||
    trace.diagnostics.relationships.length > 0 ||
    trace.diagnostics.annotations.length > 0;
  return (
    <section aria-labelledby={id} className="space-y-3 border-t border-border py-4">
      <h3 id={id} className="text-sm font-semibold [overflow-wrap:anywhere]" tabIndex={-1}>
        Trace evidence: {nodeTitle(node)}
      </h3>
      {node.kind === "task" && node.record.display_id ? (
        <ReaderLink
          readers={readers}
          target={{
            kind: "task",
            workspace: readers.workspace,
            id: node.record.slug,
            display_id: node.record.display_id,
          }}
        />
      ) : null}
      {node.kind === "blockage" ? (
        <p className="text-sm text-muted-foreground">Blockage · {PHASE[node.record.phase]}</p>
      ) : null}
      <p className="text-xs text-muted-foreground">
        {trace.partial ? "Partial scope · " : ""}
        Confirmed reach only; no prediction of resumption.
      </p>
      <div className="grid gap-3 sm:grid-cols-2">
        {lists.map(([label, keys]) => (
          <div key={label}>
            <h4 className="text-xs font-semibold">
              {label} · {keys.length}
            </h4>
            {keys.length > 0 ? (
              <ul>
                {keys.map((key) => {
                  const target = index.nodes.get(key);
                  return (
                    target && (
                      <li key={key}>
                        <Button
                          className="min-h-7 text-left [overflow-wrap:anywhere] pointer-coarse:min-h-11"
                          size="flush"
                          variant="link"
                          onClick={() => onSelect(target)}
                        >
                          {nodeTitle(target)}
                        </Button>
                      </li>
                    )
                  );
                })}
              </ul>
            ) : null}
          </div>
        ))}
      </div>
      {trace.relationships.length > 0 ? (
        <div>
          <h4 className="pb-2 text-xs font-semibold">
            Binding records ·{" "}
            {trace.relationships.reduce((sum, edge) => sum + edge.bindings.length, 0)}
          </h4>
          <ul>
            {trace.relationships.map((relation) => (
              <Relation
                index={index}
                key={`${relation.prerequisite}:${relation.waiter}`}
                readers={readers}
                relation={relation}
              />
            ))}
          </ul>
        </div>
      ) : null}
      {hasDiagnostics ? (
        <div className="space-y-2">
          <h4 className="text-xs font-semibold">Diagnostics · not part of reach</h4>
          {trace.diagnostics.cycles.length ? (
            <p className="text-xs text-warn">Dependency cycle: links stop here.</p>
          ) : null}
          <ul>
            {trace.diagnostics.annotations.map((note) => (
              <li className="flex flex-wrap gap-2 text-sm" key={JSON.stringify(note)}>
                <span>
                  {ANNOTATION[note.reason]}
                  {note.outcome ? ` · ${note.outcome.replaceAll("_", " ")}` : ""}
                  {note.delivery ? ` · ${note.delivery}` : ""}
                </span>
                {note.read_ref ? <ReaderLink readers={readers} target={note.read_ref} /> : null}
              </li>
            ))}
          </ul>
          <ul>
            {trace.diagnostics.relationships.map((relation) => (
              <Relation
                index={index}
                key={`${relation.prerequisite}:${relation.waiter}`}
                readers={readers}
                relation={relation}
              />
            ))}
          </ul>
        </div>
      ) : null}
    </section>
  );
}
