import type { BlockerJson } from "@overlord/api/client/types.gen";
import { clearBlocker, kindLabel, toneOf } from "@overlord/core/blockers/blockers";
import { sessionLink, ticketLink, usePanel } from "@overlord/core/panel/context";
import { cn } from "cn";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Age, QuestionRowShell, type RowBar } from "@/features/questions/QuestionRows";

const CHIP = { danger: "destructive", info: "info", warn: "warn" } as const;

/** What the probe of a card says: what it is for, its script a press away, how often it ran, whether it runs at all. */
function ProbeNote({ probe }: { readonly probe: NonNullable<BlockerJson["probe"]> }) {
  return (
    <div
      className={cn("flex flex-col gap-1", probe.broken && "text-warn")}
      data-slot="blocker-probe"
    >
      <span>
        <span className="font-medium">{probe.name}</span>: {probe.description}
      </span>
      <span className="tabular-nums">
        checked {probe.checks}×{probe.broken ? ", the script does not run" : ""}
      </span>
      <details>
        <summary className="w-fit cursor-pointer rounded-sm font-medium text-primary focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none">
          Script
        </summary>
        <code className="mt-1 block max-h-32 overflow-y-auto rounded-sm bg-muted px-2 py-1 font-mono text-muted-foreground text-xs break-all whitespace-pre-wrap">
          {probe.script}
        </code>
      </details>
    </div>
  );
}

/**
 * One open Blockers entry: its kind as a chip in its tone, the task held, the age, the sentence, the detail in mono (a
 * refused call, a probe's output), the probe when it has one, and Clear. The whole row opens the task's session chat,
 * or the task's panel when it has no session. A broken card draws the red bar, and one a probe cannot run, the amber;
 * a card the ladder has taken to the user says so.
 */
export function BlockerRow({
  blocker,
  now,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly now: number;
  readonly project: string;
}) {
  const { act, hrefOf, open } = usePanel();
  const tone = toneOf(blocker);
  const bar: RowBar | undefined =
    tone === "danger" ? "danger" : blocker.probe?.broken === true ? "warn" : undefined;
  const target =
    blocker.session === null
      ? { link: ticketLink(blocker.slug, project), title: `Open ${blocker.slug}` }
      : {
          link: sessionLink(blocker.session, project),
          title: `Open ${blocker.slug} in ${blocker.session}'s chat`,
        };
  return (
    <QuestionRowShell
      age={<Age at={blocker.raised} now={now} stale={false} verb="since" />}
      asker={blocker.slug}
      link={{
        follow: () => open(target.link),
        href: hrefOf(target.link),
        title: target.title,
      }}
      bar={bar}
      chip={<Badge variant={CHIP[tone]}>{kindLabel(blocker)}</Badge>}
      {...(blocker.detail === null ? {} : { detail: blocker.detail })}
      note={
        blocker.probe === null && blocker.rung < 3 ? undefined : (
          <>
            {blocker.probe === null ? null : <ProbeNote probe={blocker.probe} />}
            {blocker.rung >= 3 ? <span>Told the user</span> : null}
          </>
        )
      }
      summary={blocker.prose}
    >
      <Button
        aria-label={`Clear: ${blocker.prose}`}
        onClick={() =>
          act({
            failed: `clear ${blocker.id}`,
            label: `Cleared ${blocker.id}`,
            run: () => clearBlocker(project, blocker),
          })
        }
        size="xs"
        variant="destructive"
      >
        Clear
      </Button>
    </QuestionRowShell>
  );
}
