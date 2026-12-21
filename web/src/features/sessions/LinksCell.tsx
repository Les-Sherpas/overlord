import type { TaskLink } from "@overlord/api/client/types.gen";
import {
  type LinkChip,
  type LinkCi,
  linkChip,
  linkEndedUnmerged,
  NO_LINKS,
} from "@overlord/core/sessions/links";
import { CircleDashedIcon } from "lucide-react";
import { CopyText } from "@/components/atoms/CopyText";
import { StatusDot } from "@/components/atoms/StatusDot";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { MergeSlotTag } from "./MergeSlotTag";

/**
 * The CI verdict as a 6px dot, told apart by shape as well as colour: failed and passed filled, still running a hollow
 * ring, nothing read an empty slot that keeps the chips aligned. Only a failure takes a tone (DESIGN.md, "Stay quiet
 * until called"): green CI and a run in progress are the screen at rest.
 */
const CI_DOT: Readonly<Record<LinkCi, "destructive" | "hollow" | "muted" | "none">> = {
  fail: "destructive",
  none: "none",
  pass: "muted",
  pending: "hollow",
};

/** The most chips a cell draws before it counts the rest (“+N more”): enough to triage, never a ragged column. */
const MAX_CHIPS = 3;

/**
 * A name cut out of its middle past `max` characters, its both ends kept: `les-sherpas/sherpas-front-static` reads
 * `les-sherpas/sh…tic`, never a stub of its first letters. Shorter names are whole.
 */
function middleEllipsis(name: string, max: number): string {
  if (name.length <= max) {
    return name;
  }
  const head = Math.ceil((max - 1) / 2);
  return `${name.slice(0, head)}…${name.slice(name.length - (max - 1 - head))}`;
}

/**
 * One link, as a chip that fits one line: its CI dot, its repository's short name and its number linked for the pointer
 * (out of the tab order: the row's one control is its panel, which lists the same links), then its merge slot as a
 * `MergeSlotTag` copied on click, inline, so the pull request's number and the slot's never read alike. `pr`: the link
 * has a pull request, so a screen reader hears "pull request" before it.
 */
function Chip({ chip, pr }: { readonly chip: LinkChip; readonly pr: boolean }) {
  // The space stays outside the hidden word: an accessible name trims each element's text.
  const prWord = pr ? (
    <>
      <span className="sr-only">pull request</span>{" "}
    </>
  ) : null;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <span className="inline-flex min-w-0 items-center gap-1 font-mono text-xs text-muted-foreground">
            <StatusDot size="sm" tone={CI_DOT[chip.ci]} />
            <span className="whitespace-nowrap">{middleEllipsis(chip.repo, 20)}</span>
            {chip.url === null ? (
              <span className="min-w-0 truncate tabular-nums">
                {prWord}
                {chip.label}
              </span>
            ) : (
              <a
                className="shrink-0 rounded-sm text-primary tabular-nums underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
                href={chip.url}
                rel="noreferrer"
                tabIndex={-1}
                target="_blank"
              >
                {prWord}
                {chip.label}
                <span className="sr-only">(opens in a new tab)</span>
              </a>
            )}
            {chip.ended === null ? null : (
              <span aria-hidden="true" className="shrink-0 whitespace-nowrap italic">
                {chip.ended}
              </span>
            )}
            {chip.slot === null ? null : (
              <CopyText
                label="merge slot"
                shown={<MergeSlotTag number={chip.slot} />}
                text={chip.slot}
              />
            )}
            <span className="sr-only">{chip.words}</span>
          </span>
        }
      />
      <TooltipContent>{chip.words}</TooltipContent>
    </Tooltip>
  );
}

/**
 * The Tasks table's PR cell for one task, as Direction B draws it: one tight *row* of chips that wrap, not a ragged
 * column. The link that needs the eye (a failed check) leads; a link still open or ended without merging keeps its chip
 * (its own “closed” mark and tooltip), and the merged ones collapse to a single “+N merged”, so a merged pile never
 * grows the cell. A task with none draws a muted dashed circle, “no pull request planned”.
 */
export function LinksCell({ links }: { readonly links: readonly TaskLink[] }) {
  if (links.length === 0) {
    return (
      <Tooltip>
        <TooltipTrigger
          render={
            <span className="inline-flex items-center text-muted-foreground">
              <CircleDashedIcon
                aria-hidden="true"
                className="size-3.5 shrink-0 text-subtle-foreground"
              />
              <span className="sr-only">{NO_LINKS}</span>
            </span>
          }
        />
        <TooltipContent>{NO_LINKS}</TooltipContent>
      </Tooltip>
    );
  }
  // A failed check is what needs the eye: it leads the cluster, the rest follow in the order overlordd read them.
  // Merged links collapse to a count, and past a cap so do the remaining open ones (“+N more”): the cell stays a short
  // row whatever the ticket opens, never a ragged column.
  const kept = links.filter((link) => link.state !== "merged");
  const failed = kept.filter((link) => !linkEndedUnmerged(link) && link.checks.fail.length > 0);
  const rest = kept.filter((link) => !failed.includes(link));
  const ordered = [...failed, ...rest];
  const shown = ordered.slice(0, MAX_CHIPS);
  const hidden = ordered.length - shown.length;
  const merged = links.length - kept.length;
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
      {shown.map((link) => (
        <Chip chip={linkChip(link)} key={link.link} pr={link.pr !== null} />
      ))}
      {hidden === 0 ? null : (
        <span className="whitespace-nowrap text-xs text-subtle-foreground tabular-nums">
          +{hidden} more
        </span>
      )}
      {merged === 0 ? null : (
        <span className="whitespace-nowrap text-xs text-subtle-foreground tabular-nums">
          +{merged} merged
        </span>
      )}
    </span>
  );
}
