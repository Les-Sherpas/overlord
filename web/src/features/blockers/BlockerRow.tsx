import type { BlockerJson } from "@overlord/api/client/types.gen";
import {
  ALLOW_SCOPES,
  allowBlocker,
  byHandLabel,
  clearBlocker,
  clearsLabel,
  grantLabel,
  kindLabel,
  providerIncidentRemedy,
  revokeGuardGrant,
  toneOf,
} from "@overlord/core/blockers/blockers";
import { sessionLink, settingLink, ticketLink, usePanel } from "@overlord/core/panel/context";
import { cn } from "cn";
import {
  ChevronDownIcon,
  GitPullRequestIcon,
  HandIcon,
  HourglassIcon,
  type LucideIcon,
  TicketIcon,
  TimerIcon,
} from "lucide-react";
import { Age } from "@/components/atoms/Age";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/atoms/DropdownMenu";
import { QuestionRowShell, type RowBar } from "@/components/molecules/QuestionRowShell";
import { ClearsWhen, NoteId } from "@/features/notes/NoteRow";
import { AskMain } from "@/features/workspace/Alerts";

const CHIP = { danger: "destructive", info: "info", warn: "warn" } as const;

/** The ID chip's border, in the note chip's tones. */
const ID_TONE = { danger: "danger", info: "quiet", warn: "warn" } as const;

const CLEARS_ICONS: Readonly<Record<string, LucideIcon>> = {
  checks: GitPullRequestIcon,
  hand: HandIcon,
  merged: GitPullRequestIcon,
  "outside-pr": GitPullRequestIcon,
  task: TicketIcon,
  time: TimerIcon,
  "trunk-checks": GitPullRequestIcon,
  window: TimerIcon,
};

/** The line under a condition: its review while it has none, else how often it ran. */
function probeStatus(probe: NonNullable<BlockerJson["probe"]>): string {
  if (probe.review === "pending") {
    return "waiting for the main session to read the script before it runs";
  }
  if (probe.review === "rejected") {
    return `rejected by the main session: ${probe.reasons ?? "no reasons recorded"}`;
  }
  return `checked ${probe.checks}×${probe.broken ? ", the script does not run" : ""}`;
}

/** What the probe of a card says: what it is for, its script a press away, how often it ran, whether it runs at all. */
function ProbeNote({ probe }: { readonly probe: NonNullable<BlockerJson["probe"]> }) {
  return (
    <div
      className={cn("flex flex-col gap-1", probe.broken && "text-warn")}
      data-slot="blocker-probe"
    >
      <span>
        <span className="font-medium">{probe.title}</span>: {probe.description}
      </span>
      {Object.keys(probe.args).length === 0 ? null : (
        <span className="font-mono text-xs break-all">
          {Object.entries(probe.args)
            .map(([param, value]) => `${param}=${value}`)
            .join(" ")}
        </span>
      )}
      <span className="tabular-nums">{probeStatus(probe)}</span>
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

type RuleSwitch = NonNullable<BlockerJson["rule"]>;

/**
 * What a refused-call card says of its rule: the passes the user gave the session, each with Revoke, whether the rule
 * is switched off, and a link to its switch in Settings.
 */
function RuleNote({
  blocker,
  project,
  rule,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
  readonly rule: RuleSwitch;
}) {
  const { act, hrefOf, open } = usePanel();
  const link = settingLink(rule.setting, "security", project);
  return (
    <div className="flex flex-col gap-1" data-slot="blocker-rule">
      {rule.grants.map((grant) => (
        <span className="flex items-center gap-2" key={grant.id}>
          <span>{grantLabel(grant)}</span>
          <Button
            aria-label={`Revoke: ${grantLabel(grant)} past ${blocker.name}`}
            onClick={() =>
              act({
                failed: `revoke the pass past ${blocker.name}`,
                label: `Revoked the pass past ${blocker.name}`,
                run: () => revokeGuardGrant(project, grant),
              })
            }
            size="xs"
            variant="ghost"
          >
            Revoke
          </Button>
        </span>
      ))}
      {rule.on ? null : <span>Rule off for every session</span>}
      <a
        className="w-fit rounded-sm font-medium text-primary underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
        href={hrefOf(link)}
        onClick={(event) => {
          if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) {
            return;
          }
          event.preventDefault();
          open(link);
        }}
      >
        {rule.label}: its switch in Settings
      </a>
    </div>
  );
}

/**
 * The split button of a refused-call card whose rule is on: Allow once, and its menu of the longer passes. Each click is
 * the user's own approval; the session is told it may retry.
 */
function AllowButton({
  blocker,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
}) {
  const { act } = usePanel();
  const allow = (scope: (typeof ALLOW_SCOPES)[number]) =>
    act({
      failed: `${scope.label.toLowerCase()} for ${blocker.id}`,
      label: `${scope.label}: ${blocker.name}`,
      run: () => allowBlocker(project, blocker, scope.scope),
    });
  const [first, ...rest] = ALLOW_SCOPES;
  if (first === undefined) {
    return null;
  }
  return (
    <div className="flex items-center" data-slot="button-group">
      <Button
        aria-label={`${first.label}: ${blocker.prose}`}
        className="rounded-r-none"
        onClick={() => allow(first)}
        size="xs"
        variant="outline"
      >
        {first.label}
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger
          render={
            <Button
              aria-label={`More ways to allow: ${blocker.prose}`}
              className="rounded-l-none border-l-0 px-1"
              size="xs"
              variant="outline"
            />
          }
        >
          <ChevronDownIcon aria-hidden="true" />
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end" className="w-64">
          {rest.map((scope) => (
            <DropdownMenuItem
              className={cn("items-start", scope.scope === "forever" && "text-destructive")}
              key={scope.scope}
              onClick={() => allow(scope)}
            >
              <span className="flex flex-col">
                <span>{scope.label}</span>
                {scope.scope === "forever" ? (
                  <span className="text-muted-foreground text-xs">
                    Turns the rule off for every session
                  </span>
                ) : null}
              </span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
    </div>
  );
}

/**
 * Clear, or Done for a parked card nothing can watch. A parked card a condition watches clears itself, so it has no
 * button unless its condition does not run.
 */
function ClearButton({
  blocker,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
}) {
  const { act } = usePanel();
  if (blocker.kind === "parked" && !blocker.done_button && blocker.probe?.broken !== true) {
    return null;
  }
  const word = blocker.done_button ? "Done" : "Clear";
  return (
    <Button
      aria-label={`${word}: ${blocker.prose}`}
      onClick={() =>
        act({
          failed: `clear ${blocker.id}`,
          label: `${blocker.done_button ? "Done" : "Cleared"} ${blocker.id}`,
          run: () => clearBlocker(project, blocker),
        })
      }
      size="xs"
      variant="destructive"
    >
      {word}
    </Button>
  );
}

/**
 * One open Blockers entry: its kind as a chip in its tone, the task held, the age, the sentence, the detail in mono (a
 * refused call, a probe's output), the probe when it has one, a `provider-incident` card's remedy (asking `main` to
 * switch the session's model, while the workspace has a main session), and Clear. The whole row opens the task's session chat,
 * or the task's panel when it has no session. A broken card draws the red bar, and one a probe cannot run, the amber;
 * a card the ladder has taken to the user says so.
 */
export function BlockerRow({
  blocker,
  main,
  now,
  project,
}: {
  readonly blocker: BlockerJson;
  readonly main: string | null;
  readonly now: number;
  readonly project: string;
}) {
  const { hrefOf, open, vocab } = usePanel();
  const remedy = providerIncidentRemedy(blocker);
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
      age={<Age at={blocker.raised} now={now} verb="since" />}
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
        <div className="flex flex-col gap-1.5">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <NoteId id={blocker.id} noun="card" tone={ID_TONE[tone]} />
            <ClearsWhen
              byHand={byHandLabel(blocker.clears)}
              icon={CLEARS_ICONS[blocker.clears.kind] ?? HourglassIcon}
              label={clearsLabel(blocker.clears, vocab)}
            />
          </div>
          {blocker.probe === null ? null : <ProbeNote probe={blocker.probe} />}
          {blocker.rule === null ? null : (
            <RuleNote blocker={blocker} project={project} rule={blocker.rule} />
          )}
          {blocker.rung >= 3 ? <span>Told the user</span> : null}
        </div>
      }
      summary={blocker.prose}
    >
      {blocker.rule?.on === true ? <AllowButton blocker={blocker} project={project} /> : null}
      {main === null || remedy === null ? null : <AskMain main={main} remedy={remedy} />}
      <ClearButton blocker={blocker} project={project} />
    </QuestionRowShell>
  );
}
