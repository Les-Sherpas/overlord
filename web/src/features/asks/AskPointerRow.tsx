import type { AskJson } from "@overlord/api/client/types.gen";
import { askSummary } from "@overlord/core/asks/parseForm";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { usePanel } from "@overlord/core/panel/context";

import { word } from "@overlord/core/vocab";
import { ChevronRightIcon, MessageCircleQuestionIcon } from "lucide-react";
import { Age } from "@/components/atoms/Age";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { SessionLink } from "@/components/atoms/SessionLink";
import { BAND_ROW } from "@/components/molecules/NeedsBand";

/**
 * An ask's row in a strip that only points at it (the home's Needs you, the notification centre): who asks, its first
 * question, how long it waits, and Open, which opens the Questions list at it. It never answers: the list's row is the
 * one place an ask is answered. `named` false: the page is the asking session's own, so its name is no link and says
 * nothing new, and the question, which wraps over a few lines under a finger, is itself the button that opens it.
 */
export function AskPointerRow({
  ask,
  first,
  named = true,
}: {
  readonly ask: AskJson;
  readonly first: boolean;
  readonly named?: boolean;
}) {
  const { openAsk, vocab } = usePanel();
  const now = useNowEvery(AGE_STEP_MS);
  if (!named) {
    return (
      <li className="flex flex-col gap-1 py-1">
        <button
          className="-mx-1.5 flex min-h-11 items-center gap-2 rounded-md px-1.5 py-1 text-left hover:bg-warn/10 focus-visible:outline-2 focus-visible:outline-ring"
          onClick={() => openAsk(ask)}
          type="button"
        >
          <span className="line-clamp-4 min-w-0 flex-1 text-pretty [overflow-wrap:anywhere]">
            {askSummary(ask.html)}
          </span>
          <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0" />
        </button>
        <Age at={ask.created} className="text-2xs" now={now} verb="asked" />
      </li>
    );
  }
  return (
    <li className={BAND_ROW}>
      <Badge variant="accent">
        <MessageCircleQuestionIcon aria-hidden="true" />
        {word(vocab, "ask", { sentence: true })}
      </Badge>
      <SessionLink
        session={ask.session}
        className="font-medium hover:underline pointer-coarse:inline-flex pointer-coarse:min-h-11 pointer-coarse:min-w-11 pointer-coarse:items-center pointer-coarse:justify-center"
      >
        {ask.session}
      </SessionLink>
      <span className="min-w-0 flex-1 basis-48 truncate">
        {/* Who asks, then what: the name and the question otherwise run together as one phrase. */}
        <span aria-hidden="true" className="text-muted-foreground">
          ·{" "}
        </span>
        {askSummary(ask.html)}
      </span>
      <Age at={ask.created} className="text-2xs" now={now} verb="asked" />
      <Button
        aria-label={`Open ${ask.session}'s ask`}
        onClick={() => openAsk(ask)}
        size="sm"
        variant={first ? "default" : "ghost"}
      >
        Open
      </Button>
    </li>
  );
}
