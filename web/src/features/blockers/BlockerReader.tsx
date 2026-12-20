import type { BlockerJson } from "@overlord/api/client/types.gen";
import {
  type BlockerTone,
  byHandLabel,
  clearsLabel,
  kindLabel,
  toneOf,
} from "@overlord/core/blockers/blockers";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { cn } from "cn";
import { CheckIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Tip } from "@/components/atoms/Tooltip";
import { useHeldFailure } from "@/features/readers/heldAnswers";
import type { ReaderControls, ReaderView } from "@/features/readers/ReaderPush";
import { useCopy } from "@/lib/copy";
import { BlockerActions } from "./BlockerActions";
import { CHIP_VARIANT, clearsIcon, probeCannotRun } from "./BlockerRow";
import { Detail, ProbeSection, RuleSection, Verdict } from "./BlockerSections";
import { ClearsWhen } from "./ClearsWhen";

/** The ID chip's border for each tone of a card. */
const ID_BORDERS: Readonly<Record<BlockerTone, string>> = {
  danger: "border-destructive-border",
  info: "border-border-strong",
  warn: "border-warn-border",
};

/** The box around "Clears when": quiet by default, the warn triplet when the probe cannot run. */
const CLEARS_BOX = {
  plain: "border-border bg-card text-foreground",
  warn: "border-warn-border bg-warn-soft text-warn",
} as const;

/**
 * What to do when the probe a card waits on cannot run: the card clears by hand, or the holder is asked for a probe that
 * passes review; when its condition cannot fire now, why and what to wait on instead. Null while the probe can run and fire.
 */
function probeAdvice(blocker: BlockerJson): string | null {
  const probe = blocker.probe;
  if (blocker.will_not_fire !== null) {
    const holder = blocker.session ?? blocker.slug;
    return `Will not fire: ${blocker.will_not_fire}, and nothing is due to wake it. ${holder} was told once to wait on the thing it needs instead of a turn.`;
  }
  if (probe === null || !probeCannotRun(blocker)) {
    return null;
  }
  const why =
    probe.review === "rejected" ? "its review rejected the script" : "its script does not run";
  const holder = blocker.session ?? blocker.slug;
  return `The probe never ran: ${why}. Clear the card by hand once the condition holds, or ask ${holder} for a probe that passes review.`;
}

/**
 * The card's ID chip, the handle the owner cites in chat (`B57`): one press copies it, and the chip says "Copied" for a
 * moment.
 */
function CardId({ id, tone }: { readonly id: string; readonly tone: BlockerTone }) {
  const { copied, copy } = useCopy("The ID couldn't be copied");
  return (
    <Tip text="Copy ID">
      <button
        aria-label={copied ? `Copied ${id}` : `Copy card ID ${id}`}
        className={`inline-flex h-6 shrink-0 items-center rounded-md border bg-card px-1.5 ${ID_BORDERS[tone]} font-mono text-xs font-medium text-foreground outline-none hover:bg-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring pointer-coarse:h-11`}
        data-slot="card-id"
        onClick={() => copy(id)}
        type="button"
      >
        {copied ? (
          <>
            <CheckIcon aria-hidden="true" className="mr-1 size-3" />
            Copied
          </>
        ) : (
          id
        )}
      </button>
    </Tip>
  );
}

/** The first line of a reader: kind chip, the task held, its session, the age, and the ID chip, always visible, at the end. */
function BlockerMeta({ blocker, now }: { readonly blocker: BlockerJson; readonly now: number }) {
  const tone = toneOf(blocker);
  return (
    <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground">
      <Badge variant={CHIP_VARIANT[tone]}>{kindLabel(blocker)}</Badge>
      <span className="font-medium text-foreground">{blocker.slug}</span>
      {blocker.session === null ? null : (
        <>
          <span aria-hidden="true">·</span>
          <span>{blocker.session}</span>
        </>
      )}
      <span aria-hidden="true">·</span>
      <span className="tabular-nums">since {agoPast(blocker.raised, now)}</span>
      <span className="ml-auto">
        <CardId id={blocker.id} tone={tone} />
      </span>
    </div>
  );
}

/** What clears the card, the whole condition in a box of its own; warn, with what to do, when its probe cannot run. */
function ClearsBox({ blocker }: { readonly blocker: BlockerJson }) {
  const { vocab } = usePanel();
  const advice = probeAdvice(blocker);
  const failure = useHeldFailure("blockers", blocker.id);
  return (
    <div className="flex max-w-[68ch] flex-col gap-2">
      <div
        className={cn(
          "flex flex-col gap-1.5 rounded-lg border px-3 py-2.5 text-sm",
          CLEARS_BOX[advice === null ? "plain" : "warn"],
        )}
        data-slot="blocker-clears"
        data-tone={advice === null ? "plain" : "warn"}
      >
        <ClearsWhen
          byHand={byHandLabel(blocker.clears)}
          icon={clearsIcon(blocker)}
          label={clearsLabel(blocker.clears, vocab)}
          wrap
        />
        {advice === null ? null : <p className="pl-6 text-pretty">{advice}</p>}
        {blocker.rung >= 3 ? <p className="pl-6 text-xs">Told the user</p> : null}
      </div>
      {failure === null ? null : (
        <ErrorLine className="text-pretty" size="sm">
          {failure}
        </ErrorLine>
      )}
    </div>
  );
}

/** The reader's body: the clears box, then the detail, the verdict, the probe and the rule, each only while the card has it. */
function BlockerBody({
  blocker,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
}) {
  return (
    <div className="flex flex-col gap-5">
      <ClearsBox blocker={blocker} />
      {blocker.detail === null ? null : <Detail blocker={blocker} detail={blocker.detail} />}
      {blocker.probe === null ? null : <Verdict probe={blocker.probe} />}
      {blocker.probe === null ? null : <ProbeSection probe={blocker.probe} />}
      {blocker.rule === null ? null : (
        <RuleSection blocker={blocker} project={project} rule={blocker.rule} />
      )}
    </div>
  );
}

/**
 * One Blockers entry as the push frame's reader: the meta line (kind chip, task, session, age, copyable ID), the card's
 * sentence as its title, the clears box and the details as sections, and the pinned bar. `controls` is not used: a clear
 * hides the entry and the frame advances past it.
 */
export function blockerReaderView(
  blocker: BlockerJson,
  _controls: ReaderControls,
  context: { readonly main: string | null; readonly now: number; readonly project: string },
): ReaderView {
  return {
    actions: (
      <BlockerActions
        blocker={blocker}
        main={context.main}
        now={context.now}
        project={context.project}
      />
    ),
    body: <BlockerBody blocker={blocker} project={context.project} />,
    heading: blocker.prose,
    meta: <BlockerMeta blocker={blocker} now={context.now} />,
  };
}
