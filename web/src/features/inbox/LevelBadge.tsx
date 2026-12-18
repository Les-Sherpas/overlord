import type { Todo } from "@overlord/api/client/types.gen";
import { TriangleAlertIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { LevelBars } from "@/components/atoms/LevelBars";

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
      <span className="sr-only">no priority</span>
    ) : (
      <span className="inline-flex items-center gap-1.5 text-xs text-subtle-foreground">
        <LevelBars filled={0} />
        <span className={none === "bars" ? "sr-only" : undefined}>
          {none === "bars" ? "no priority" : "none"}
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
        <span className={wordClass}>critical</span>
      </Badge>
    );
  }
  return (
    <span className={`inline-flex items-center gap-1.5 text-xs ${LEVEL_TONES[level]}`}>
      <LevelBars filled={BARS[level]} />
      <span className={wordClass}>{level.toLowerCase()}</span>
    </span>
  );
}
