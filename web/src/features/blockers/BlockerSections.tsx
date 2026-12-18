import type { BlockerJson } from "@overlord/api/client/types.gen";
import { grantLabel, revokeGuardGrant } from "@overlord/core/blockers/blockers";
import { settingLink, usePanel } from "@overlord/core/panel/context";
import { cn } from "cn";
import { MaximizeIcon } from "lucide-react";
import { Fragment, type ReactNode, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { InlineCode } from "@/components/atoms/InlineCode";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { CopyButton } from "@/components/molecules/CopyButton";
import { followInApp } from "@/lib/links";

/** How many trailing lines of a card's detail the reader shows before "All N". */
export const DETAIL_TAIL_LINES = 9;

type ProbeJson = NonNullable<BlockerJson["probe"]>;
type RuleJson = NonNullable<BlockerJson["rule"]>;

/** What the detail of a card is, as its section says: a refused call, the provider's own answer, or a plain detail. */
function detailLabel(blocker: Pick<BlockerJson, "name" | "kind">): string {
  if (blocker.kind === "rule") {
    return "Refused call";
  }
  return blocker.name === "provider-incident" ? "Provider output" : "Detail";
}

/** The line under a probe: its review while it has none, else how often it ran. */
function probeStatus(probe: ProbeJson): string {
  if (probe.review === "pending") {
    return "waiting for a reviewer to read the script before it runs";
  }
  if (probe.review === "rejected") {
    return "rejected by its reviewer, so it never ran";
  }
  return `checked ${probe.checks}×${probe.broken ? ", the script does not run" : ""}`;
}

/** `text` with each `` `code` `` span drawn as inline code: the reviewer writes prose with code in backticks. */
function ProseWithCode({ text }: { readonly text: string }) {
  return (
    <>
      {text.split(/(`[^`]+`)/u).map((part, index) =>
        part.startsWith("`") && part.endsWith("`") && part.length > 2 ? (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts are a fixed split of one string
          <InlineCode key={index} variant="prose">
            {part.slice(1, -1)}
          </InlineCode>
        ) : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the parts are a fixed split of one string
          <Fragment key={index}>{part}</Fragment>
        ),
      )}
    </>
  );
}

/** A reader section: its small label, what sits at the label's end (Copy, All N), then its content. */
function Section({
  label,
  end,
  children,
}: {
  readonly label: string;
  readonly end?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <section aria-label={label} className="flex flex-col gap-2" data-slot="blocker-section">
      <div className="flex min-h-7 items-center justify-between gap-2">
        <SectionHeading size="2xs">{label}</SectionHeading>
        {end === undefined ? null : <div className="flex items-center gap-1">{end}</div>}
      </div>
      {children}
    </section>
  );
}

/** The reviewer's reasons for rejecting a probe, as prose with inline code, with Copy. */
export function Verdict({ probe }: { readonly probe: ProbeJson }) {
  if (probe.reasons === null) {
    return null;
  }
  const reasons = probe.reasons;
  return (
    <Section
      end={
        <CopyButton label="the verdict" size="xs" text={reasons} variant="ghost">
          Copy
        </CopyButton>
      }
      label="Reviewer's verdict"
    >
      <div className="flex max-w-[68ch] flex-col gap-3 text-pretty font-sans text-sm leading-relaxed">
        {reasons.split(/\n{2,}/u).map((paragraph) => (
          <p key={paragraph}>
            <ProseWithCode text={paragraph} />
          </p>
        ))}
      </div>
    </Section>
  );
}

/** The card's detail in mono: the last `DETAIL_TAIL_LINES` lines, "All N" showing the rest, Copy taking all of it. */
export function Detail({
  blocker,
  detail,
}: {
  readonly blocker: BlockerJson;
  readonly detail: string;
}) {
  const [all, setAll] = useState(false);
  const lines = detail.split("\n");
  const cut = !all && lines.length > DETAIL_TAIL_LINES;
  const shown = cut ? lines.slice(-DETAIL_TAIL_LINES) : lines;
  const label = detailLabel(blocker);
  return (
    <Section
      end={
        <>
          {lines.length > DETAIL_TAIL_LINES ? (
            <span className="text-xs text-muted-foreground tabular-nums">
              {cut ? `last ${DETAIL_TAIL_LINES} of ${lines.length} lines` : `${lines.length} lines`}
            </span>
          ) : null}
          <CopyButton label={label.toLowerCase()} size="xs" text={detail} variant="ghost">
            Copy
          </CopyButton>
          {lines.length > DETAIL_TAIL_LINES ? (
            <Button aria-pressed={all} onClick={() => setAll(!all)} size="xs" variant="ghost">
              <MaximizeIcon aria-hidden="true" />
              {all ? "Last 9" : `All ${lines.length}`}
            </Button>
          ) : null}
        </>
      }
      label={label}
    >
      <pre
        className="max-h-96 overflow-auto rounded-md border border-border-faint bg-muted px-3 py-2 font-mono text-xs leading-relaxed whitespace-pre-wrap text-foreground [overflow-wrap:anywhere]"
        data-slot="blocker-detail"
      >
        {shown.join("\n")}
      </pre>
    </Section>
  );
}

/** What the probe of a card says: what it is for, its arguments, how often it ran, and its script folded. */
export function ProbeSection({ probe }: { readonly probe: ProbeJson }) {
  const args = Object.entries(probe.args)
    .map(([param, value]) => `${param}=${value}`)
    .join(" ");
  const scriptLines = probe.script.trimEnd().split("\n").length;
  return (
    <Section label="Probe">
      <div
        className={cn("flex max-w-[68ch] flex-col gap-1 text-sm", probe.broken && "text-warn")}
        data-slot="blocker-probe"
      >
        <p className="text-pretty">
          <span className="font-semibold">{probe.title}</span>: {probe.description}
        </p>
        {args === "" ? null : <p className="font-mono text-xs break-all">{args}</p>}
        <p className="text-xs text-muted-foreground tabular-nums">{probeStatus(probe)}</p>
      </div>
      <details className="group/script text-xs">
        <summary className="w-fit cursor-pointer rounded-sm font-medium text-primary focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:py-3">
          Script · {scriptLines} {scriptLines === 1 ? "line" : "lines"}
        </summary>
        <pre className="mt-1.5 max-h-64 overflow-auto rounded-md border border-border-faint bg-muted px-3 py-2 font-mono leading-relaxed whitespace-pre-wrap text-muted-foreground [overflow-wrap:anywhere]">
          {probe.script}
        </pre>
      </details>
    </Section>
  );
}

/** The rule a refused call hit: the passes the user gave the session, each with Revoke, whether it is off, its switch in Settings. */
export function RuleSection({
  blocker,
  project,
  rule,
}: {
  readonly blocker: BlockerJson;
  readonly project: string;
  readonly rule: RuleJson;
}) {
  const { act, hrefOf, open } = usePanel();
  const link = settingLink(rule.setting, "security", project);
  return (
    <Section label="Rule">
      <div className="flex max-w-[68ch] flex-col gap-2 text-sm" data-slot="blocker-rule">
        <p className="font-medium">{rule.label}</p>
        {rule.grants.map((grant) => (
          <p className="flex items-center gap-2" key={grant.id}>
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
          </p>
        ))}
        {rule.on ? null : <p className="text-warn">Rule off for every session</p>}
        <a
          className="w-fit rounded-sm font-medium text-primary underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
          href={hrefOf(link)}
          onClick={(event) => followInApp(event, () => open(link))}
        >
          {rule.label}: its switch in Settings
        </a>
      </div>
    </Section>
  );
}
