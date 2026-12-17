import type { Todo } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { levelName } from "@overlord/core/inbox/marks";
import { stateWord } from "@overlord/core/vocab";
import { TriangleAlertIcon } from "lucide-react";
import { Badge, BRACKET_TAG } from "@/components/ui/badge";
import { badgesText } from "./badges.i18n";

/** How many of a priority mark's three bars a level fills; critical draws its own mark. */
const BARS: Readonly<Record<Exclude<Todo["level"], "CRITICAL" | "NONE">, number>> = {
  HIGH: 3,
  LOW: 1,
  MEDIUM: 2,
};

/** Each level's tone: high in the warn hue, medium the text's, low receding. */
const LEVEL_TONES: Readonly<Record<Exclude<Todo["level"], "CRITICAL" | "NONE">, string>> = {
  HIGH: "text-warn",
  LOW: "text-subtle-foreground",
  MEDIUM: "text-muted-foreground",
};

/** A priority mark: three bars, the first `filled` of them drawn full. */
function Bars({ filled }: { readonly filled: number }) {
  return (
    <svg aria-hidden="true" className="size-3 shrink-0" viewBox="0 0 12 12">
      {[0, 1, 2].map((i) => (
        <rect
          fill="currentColor"
          height={4 + i * 3}
          key={i}
          opacity={i < filled ? 1 : 0.25}
          rx="0.75"
          width="2.5"
          x={1 + i * 3.75}
          y={11 - (4 + i * 3)}
        />
      ))}
    </svg>
  );
}

/**
 * A todo's level, scanned at a glance: critical as the destructive triplet with an alert mark, the one loud thing in a
 * column; high, medium and low as three bars filled by rank and named beside them, high in the warn hue, low receding;
 * none as nothing. Where none must still be seen, `none` draws it: `bars` the three bars empty, unnamed (a control
 * The user clicks to set one), `named` the empty bars and its name (a menu's option). `brief` draws the mark alone on a
 * phone, the word said to a screen reader only.
 */
export function LevelBadge({
  level,
  none,
  brief = false,
}: {
  readonly level: Todo["level"];
  readonly none?: "bars" | "named";
  readonly brief?: boolean;
}) {
  if (level === "NONE") {
    return none === undefined ? (
      <span className="sr-only">{badgesText("noPriority")}</span>
    ) : (
      <span className="inline-flex items-center gap-1.5 text-xs text-subtle-foreground">
        <Bars filled={0} />
        <span className={none === "bars" ? "sr-only" : undefined}>
          {none === "bars" ? badgesText("noPriority") : levelName("NONE")}
        </span>
      </span>
    );
  }
  // `brief` (a phone's row, where the line has room for marks only): the word stays for a screen reader.
  const wordClass = brief ? "max-md:sr-only" : undefined;
  if (level === "CRITICAL") {
    return (
      <Badge className={brief ? "max-md:px-1" : undefined} variant="destructive">
        <TriangleAlertIcon aria-hidden="true" />
        <span className={wordClass}>{levelName("CRITICAL")}</span>
      </Badge>
    );
  }
  return (
    <span className={`inline-flex items-center gap-1.5 text-xs ${LEVEL_TONES[level]}`}>
      <Bars filled={BARS[level]} />
      <span className={wordClass}>{levelName(level)}</span>
    </span>
  );
}

/** A todo's state as a badge: an ask in the info tone, an error in the destructive one, the rest plain. */
export function TodoStateBadge({
  state,
  vocab,
}: {
  readonly state: string;
  readonly vocab: Vocab;
}) {
  let tone: "info" | "destructive" | "outline" = "outline";
  if (state === "ask") {
    tone = "info";
  } else if (state === "error") {
    tone = "destructive";
  }
  // A state is a bracketed tag, like a terminal's status column: `[in progress]`. The brackets are drawn, never read.
  return (
    // i18n-ignore: badge variants
    <Badge className={BRACKET_TAG} variant={tone === "outline" ? "ghost" : tone}>
      {stateWord(vocab, "todo", state)}
    </Badge>
  );
}
