import type { TaskLink } from "@overlord/api/client/types.gen";
import {
  type LinkChip,
  type LinkCi,
  linkChip,
  linkEndedUnmerged,
  NO_LINKS,
} from "@overlord/core/sessions/links";
import { CircleDashedIcon } from "lucide-react";
import { Fragment } from "react";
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
 * One link, as a chip of whole tokens: its CI dot, its repository's short name, its number linked for the pointer (out
 * of the tab order: the row's one control is its panel, which lists the same links), then its merge slot as a
 * `MergeSlotTag` copied on click, so the pull request's number and the slot's never read alike. No token is ever cut:
 * a chip too wide for its cell wraps between tokens, and in a cell narrower than 10rem (`@container/links`) the
 * repository's name leaves (`#928 slot #1131`), still said on hover and to a screen reader (`chip.words`). `pr`: the
 * link has a pull request, so a screen reader hears "pull request" before it.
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
          <span
            className="inline-flex max-w-full min-w-0 flex-wrap items-center gap-x-1 gap-y-0.5 font-mono text-xs text-muted-foreground"
            data-slot="link-chip"
          >
            <StatusDot size="sm" tone={CI_DOT[chip.ci]} />
            <span
              aria-hidden="true"
              className="min-w-0 @max-[10rem]/links:hidden"
              data-slot="link-repo"
            >
              {/* A name wider than the cell breaks after a `-` (`sherpas-` / `infrastructure`), never inside a word. */}
              {chip.repo.split(/(?<=-)/u).map((part, i) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: the parts are positions in one name, redrawn whole
                <Fragment key={i}>
                  {i === 0 ? null : <wbr />}
                  <span className="whitespace-nowrap">{part}</span>
                </Fragment>
              ))}
            </span>
            {chip.url === null ? (
              <span className="whitespace-nowrap tabular-nums">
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
              <span className="inline-flex shrink-0 whitespace-nowrap">
                <CopyText
                  label="merge slot"
                  shown={<MergeSlotTag number={chip.slot} />}
                  text={chip.slot}
                />
              </span>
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
    // Its own container from `sm` (a table column of a definite width): a chip drops its repository's name by the
    // cell's width, not the page's. On a phone the cell folds into a line of content-sized items, where a size container
    // would collapse to nothing, so the name stays and wraps between its tokens.
    <span className="flex w-full min-w-0 flex-wrap items-center gap-x-2 gap-y-1 overflow-hidden sm:@container/links">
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
