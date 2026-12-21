import type { TaskLink } from "@overlord/api/client/types.gen";
import { type LinkChip, type LinkCi, linkChip, NO_LINKS } from "@overlord/core/sessions/links";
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
 * One link: its CI dot, its repository's short name, its number linked for the pointer (out of the tab order: the row's
 * one control is its panel, which lists the same links), and its merge slot as a `MergeSlotTag` copied on click, so
 * the pull request's number and the slot's never read alike. `pr`: the link has a pull request, so its label is that
 * number and a screen reader hears "pull request" before it.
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
          <span className="inline-flex max-w-full min-w-0 flex-wrap items-center gap-x-1 font-mono text-xs text-muted-foreground">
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
              <span aria-hidden="true" className="shrink-0 italic">
                {chip.ended}
              </span>
            )}
            {chip.slot === null ? null : (
              // On a line of its own under the repository's name: the column's width never holds the pull request
              // and the tag on one line, so the tag always wraps here rather than wherever a name's length puts it.
              <span className="flex basis-full pl-2.5" data-slot="link-chip-slot">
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
 * The Tasks table's PR column for one task: one chip per pull request it opened, in any repository, pending ones
 * included (`Subject.links`). A task with none draws a muted dashed circle, "no pull request planned".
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
  return (
    <span className="flex min-w-0 flex-col items-start gap-0.5">
      {links.map((link) => (
        <Chip chip={linkChip(link)} key={link.link} pr={link.pr !== null} />
      ))}
    </span>
  );
}
