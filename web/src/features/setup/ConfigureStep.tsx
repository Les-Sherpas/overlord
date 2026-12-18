import type { Snapshot } from "@overlord/api/client/types.gen";
import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import type { Outcome } from "@overlord/core/setup/steps";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CircleAlert } from "lucide-react";
import { buttonVariants } from "@/components/atoms/Button";
import { TechnicalDetail } from "./TechnicalDetail";

/**
 * A create that stopped after the workspace was recorded: that it exists, what the snapshot records it has so far, and
 * the server's words folded.
 */
function Partway({
  error,
  table,
  vocab,
}: {
  readonly error: string;
  readonly table: Snapshot["table"] | undefined;
  readonly vocab: Vocab;
}) {
  const recorded = table?.sessions.filter(
    (a) => a.retired === null && a.name !== table.workspace.main,
  );
  return (
    <div
      className="flex w-full max-w-prose gap-2 rounded-lg border border-warn-border bg-warn-soft px-3 py-2 text-warn outline-none"
      data-step-focus
      role="alert"
      tabIndex={-1}
    >
      <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0" />
      <div className="flex min-w-0 flex-col gap-1">
        <p className="text-pretty font-medium">
          The {word(vocab, "workspace")} exists, but creating it stopped before the end.
        </p>
        {table === undefined || recorded === undefined ? null : (
          <p className="text-pretty">
            {recorded.length === 0
              ? `It has ${table.workspace.main}, the ${word(vocab, "main-session")}; no ${word(vocab, "session")} started.`
              : `It has ${table.workspace.main}, the ${word(vocab, "main-session")}, and ${recorded.length} ${word(vocab, "session", { count: recorded.length })}: ${recorded.map((a) => a.name).join(", ")}. The panel shows which of them run.`}
          </p>
        )}
        <TechnicalDetail text={error} />
      </div>
    </div>
  );
}

/**
 * The way on to a workspace that exists, and to its settings. A create that stopped partway says what the workspace
 * has so far, as the snapshot records it, with the server's words
 * folded. Its first element takes focus when the page opens on it.
 */
export function ConfigureStep({
  project,
  outcome,
}: {
  readonly project: string;
  readonly outcome: Outcome | null;
}) {
  const panel = useQuery(snapshotQuery(project)).data;
  const vocab = panel?.vocab ?? NO_VOCAB;
  const search = { project };
  const partial = outcome?.error ?? null;
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-6 rounded-lg border bg-card p-6">
      {partial === null ? null : <Partway error={partial} table={panel?.table} vocab={vocab} />}
      <div className="flex flex-wrap items-center justify-center gap-2">
        <Link
          className={buttonVariants()}
          data-step-focus={outcome === null ? true : undefined}
          search={search}
          to="/"
        >
          Talk to the {word(vocab, "main-session")}
        </Link>
        <Link className={buttonVariants({ variant: "outline" })} search={search} to="/tasks">
          Open {word(vocab, "ticket", { many: true })}
        </Link>
        <Link
          className="w-fit px-2 py-1 font-medium text-primary underline-offset-4 hover:underline pointer-coarse:py-3"
          search={search}
          to="/settings"
        >
          All settings
        </Link>
      </div>
    </div>
  );
}
