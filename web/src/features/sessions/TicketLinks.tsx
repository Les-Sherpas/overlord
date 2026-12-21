import type { TaskLink } from "@overlord/api/client/types.gen";
import { type FailedCheckView, linkDetail, NO_LINKS } from "@overlord/core/sessions/links";
import { CircleXIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Tip } from "@/components/atoms/Tooltip";
import { CiProgress } from "./CiProgress";
import { MergeSlotTag } from "./MergeSlotTag";

const LINK =
  "rounded-sm text-primary underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none";

function ExternalLink({ href, children }: { readonly href: string; readonly children: ReactNode }) {
  return (
    <a className={LINK} href={href} rel="noreferrer" target="_blank">
      {children}
      <span className="sr-only">(opens in a new tab)</span>
    </a>
  );
}

/** A failed check: the danger mark, its name linked to its page, its failed step, and its log as a monospace block. */
function FailedCheck({ check }: { readonly check: FailedCheckView }) {
  return (
    <li className="flex min-w-0 flex-col gap-1">
      <span className="flex min-w-0 items-baseline gap-1.5">
        <CircleXIcon
          aria-hidden="true"
          className="size-3.5 shrink-0 self-center text-destructive"
        />
        <span className="sr-only">Failed:</span>
        <span className="min-w-0 font-mono text-xs [overflow-wrap:anywhere]">
          {check.url === null ? (
            check.name
          ) : (
            <ExternalLink href={check.url}>{check.name}</ExternalLink>
          )}
        </span>
        {check.step === null ? null : (
          <span className="min-w-0 font-mono text-muted-foreground text-xs [overflow-wrap:anywhere]">
            {check.step}
          </span>
        )}
      </span>
      {check.log === null ? null : (
        <pre className="max-h-40 overflow-auto whitespace-pre-wrap rounded-md bg-muted px-2 py-1.5 font-mono text-xs [overflow-wrap:anywhere]">
          {check.log}
        </pre>
      )}
    </li>
  );
}

/**
 * One pull request: its title (`overlord #1077`) as a primary link, a screen reader hearing "pull request" before it;
 * its merge slot on a line of its own as a `MergeSlotTag` and the slot's state, so the two numbers never read alike.
 */
function LinkEntry({ link }: { readonly link: TaskLink }) {
  const detail = linkDetail(link);
  const title = (
    <>
      {link.pr === null ? null : (
        // The space stays outside the hidden word: an accessible name trims each element's text.
        <>
          <span className="sr-only">Pull request</span>{" "}
        </>
      )}
      {detail.title}
    </>
  );
  return (
    <li className="flex min-w-0 flex-col gap-0.5" data-slot="ticket-link">
      <span className="flex min-w-0 flex-wrap items-baseline gap-x-1.5">
        <span className="font-medium font-mono tabular-nums">
          {detail.url === null ? title : <ExternalLink href={detail.url}>{title}</ExternalLink>}
        </span>
        <span className="text-muted-foreground text-xs">{detail.state}</span>
      </span>
      <span className="min-w-0 truncate font-mono text-muted-foreground text-xs">
        {detail.target}
      </span>
      {detail.slotNumber === null ? null : (
        <span
          className="flex min-w-0 flex-wrap items-center gap-x-1.5 text-muted-foreground text-xs"
          data-slot="ticket-link-slot"
        >
          <span aria-hidden="true" className="inline-flex items-center gap-x-1.5">
            <MergeSlotTag number={detail.slotNumber} />
            <span>{detail.slotState}</span>
          </span>
          <span className="sr-only">{detail.slot}</span>
        </span>
      )}
      {detail.selfReview === null ? null : (
        <Tip text={detail.selfReviewTitle ?? undefined}>
          <span className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
            {detail.selfReview}
          </span>
        </Tip>
      )}
      {detail.endedUnmerged || link.checks.runs.length === 0 ? (
        <span className="text-muted-foreground text-xs tabular-nums">{detail.ci}</span>
      ) : (
        <span className="flex min-w-0 flex-wrap items-center gap-x-2 text-muted-foreground text-xs tabular-nums">
          <CiProgress checks={link.checks} kind="branch" />
          {link.checks.ignored > 0 ? <span>{link.checks.ignored} ignored</span> : null}
        </span>
      )}
      {link.trunk.map((ci) =>
        detail.endedUnmerged || ci.checks.runs.length === 0 ? null : (
          <span
            className="flex min-w-0 flex-wrap items-center gap-x-2 text-muted-foreground text-xs tabular-nums"
            key={ci.kind}
          >
            <CiProgress checks={ci.checks} kind={ci.kind} />
          </span>
        ),
      )}
      {detail.failed.length === 0 ? null : (
        <ul
          aria-label={`Failed checks of ${detail.title}`}
          className="mt-1 flex min-w-0 flex-col gap-2"
        >
          {detail.failed.map((check) => (
            <FailedCheck check={check} key={check.name} />
          ))}
        </ul>
      )}
    </li>
  );
}

/**
 * The ticket's pull requests (`Subject.links`), in any repository, pending ones included: each with its state, its
 * merge slot, its self-review, its head's CI progress (`CiProgress`) and every failed check with its step and log. A line says when every
 * one merged.
 */
export function TicketLinks({
  links,
  allMerged,
}: {
  readonly links: readonly TaskLink[];
  readonly allMerged: boolean;
}) {
  return (
    <section aria-label="Pull requests" className="flex min-w-0 flex-col gap-1">
      <h3 className="font-semibold text-xs">
        <span aria-hidden="true" className="mr-1.5 text-primary">
          #
        </span>
        Pull requests
        {links.length === 0 ? null : (
          <span className="ml-1.5 font-normal text-muted-foreground tabular-nums">
            {links.length}
          </span>
        )}
      </h3>
      {links.length === 0 ? (
        <p className="text-muted-foreground text-xs">{NO_LINKS}</p>
      ) : (
        <>
          {allMerged ? (
            <p className="text-muted-foreground text-xs">Every pull request merged.</p>
          ) : null}
          <ul className="flex min-w-0 flex-col gap-3">
            {links.map((link) => (
              <LinkEntry key={link.link} link={link} />
            ))}
          </ul>
        </>
      )}
    </section>
  );
}
