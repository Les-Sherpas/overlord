import type { TaskLink } from "@overlord/api/client/types.gen";
import { type FailedCheckView, linkDetail, noLinksText } from "@overlord/core/sessions/links";
import { CircleXIcon } from "lucide-react";
import { CiProgress } from "./CiProgress";
import { sessionsText } from "./sessions.i18n";

const LINK =
  "rounded-sm text-primary underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none";

function ExternalLink({ href, children }: { readonly href: string; readonly children: string }) {
  return (
    <a className={LINK} href={href} rel="noreferrer" target="_blank">
      {children}
      <span className="sr-only">{sessionsText("newTab")}</span>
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
        <span className="sr-only">{sessionsText("failed")}</span>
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

function LinkEntry({ link }: { readonly link: TaskLink }) {
  const detail = linkDetail(link);
  return (
    <li className="flex min-w-0 flex-col gap-0.5" data-slot="ticket-link">
      <span className="flex min-w-0 flex-wrap items-baseline gap-x-1.5">
        <span className="font-medium font-mono">
          {detail.url === null ? (
            detail.title
          ) : (
            <ExternalLink href={detail.url}>{detail.title}</ExternalLink>
          )}
        </span>
        <span className="text-muted-foreground text-xs">{detail.state}</span>
      </span>
      <span className="min-w-0 truncate font-mono text-muted-foreground text-xs">
        {detail.target}
      </span>
      {detail.slot === null ? null : (
        <span className="text-muted-foreground text-xs">{detail.slot}</span>
      )}
      {detail.review === null ? null : (
        <span className="text-muted-foreground text-xs [overflow-wrap:anywhere]">
          {detail.review}
        </span>
      )}
      {link.checks.runs.length === 0 ? (
        <span className="text-muted-foreground text-xs tabular-nums">{detail.ci}</span>
      ) : (
        <span className="flex min-w-0 flex-wrap items-center gap-x-2 text-muted-foreground text-xs tabular-nums">
          <CiProgress checks={link.checks} />
          {link.checks.ignored > 0 ? (
            <span>{sessionsText("ignored", { n: link.checks.ignored })}</span>
          ) : null}
        </span>
      )}
      {detail.failed.length === 0 ? null : (
        <ul
          aria-label={sessionsText("failedChecksOf", { title: detail.title })}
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
 * merge slot, its review, its head's CI progress (`CiProgress`) and every failed check with its step and log. A line says when every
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
    <section aria-label={sessionsText("pullRequests")} className="flex min-w-0 flex-col gap-1">
      <h3 className="font-semibold text-xs">
        <span aria-hidden="true" className="mr-1.5 text-primary">
          #
        </span>
        {sessionsText("pullRequests")}
        {links.length === 0 ? null : (
          <span className="ml-1.5 font-normal text-muted-foreground tabular-nums">
            {links.length}
          </span>
        )}
      </h3>
      {links.length === 0 ? (
        <p className="text-muted-foreground text-xs">{noLinksText()}</p>
      ) : (
        <>
          {allMerged ? (
            <p className="text-muted-foreground text-xs">{sessionsText("everyMerged")}</p>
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
