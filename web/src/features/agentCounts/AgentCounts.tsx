import { agentCountsQuery } from "@overlord/api/agentCounts/query";
import { agentCountWords } from "@overlord/core/agentCounts/words";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { BotIcon } from "lucide-react";
import { Fragment } from "react";
import { SHEET_ROW, STRIP_CELL } from "@/components/page/strip";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";

/**
 * Every workspace's sessions, their running agents and those agents' running subagents: the host's counts, as the usage
 * line beside it is the host's. In the footer strip (`strip`) the figures alone (`3 · 2 · 4`) until `xl`, each with its
 * noun from there, a tooltip spelling out each count; at the foot of a phone's rail sheet (`sheet`) the worded line.
 * Nothing before the first read.
 */
export function AgentCounts({
  project,
  variant = "strip",
}: {
  readonly project: string;
  readonly variant?: "strip" | "sheet";
}) {
  const counts = useQuery(agentCountsQuery(project)).data;
  if (counts === undefined) {
    return null;
  }
  const words = agentCountWords(counts);
  if (variant === "sheet") {
    return (
      <div className={cn(SHEET_ROW, "tabular-nums")}>
        <BotIcon aria-hidden="true" />
        <span className="truncate">{words.line}</span>
      </div>
    );
  }
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          // A button, so the keyboard reaches the tooltip too; pressing it does nothing else.
          <button
            aria-label={words.line}
            className={cn(STRIP_CELL, "shrink-0 cursor-default tabular-nums")}
            type="button"
          />
        }
      >
        <BotIcon aria-hidden="true" className="size-3.5" />
        <span aria-hidden="true">
          {words.parts.map((part, index) => (
            <Fragment key={part.noun}>
              {index > 0 ? " · " : null}
              {part.figure}
              <span className="max-xl:hidden"> {part.noun}</span>
            </Fragment>
          ))}
        </span>
      </TooltipTrigger>
      <TooltipContent className="max-w-none flex-col items-start">
        {words.details.map((line) => (
          <span key={line}>{line}</span>
        ))}
      </TooltipContent>
    </Tooltip>
  );
}
