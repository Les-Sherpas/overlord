import { cn } from "cn";
import type { LucideIcon } from "lucide-react";
import type { ComponentProps } from "react";
import { Badge, BRACKET_TAG } from "@/components/atoms/Badge";
import { Tip } from "@/components/atoms/Tooltip";

export type StateTagTone = "outline" | "ghost" | "ok" | "warn" | "info" | "destructive" | "purple";

/** What a tag says: its word, its tone and the icon it reads by. A feature maps its own states to it. */
export type StateLook = {
  readonly word: string;
  readonly tone: StateTagTone;
  readonly icon?: LucideIcon | null;
  /** Grey whatever its tone: a state nothing updates any more. */
  readonly quiet?: boolean;
};

/** A line tag's text colour per tone. */
const LINE_TONE: Readonly<Record<StateTagTone, string>> = {
  destructive: "text-destructive",
  ghost: "text-subtle-foreground",
  info: "text-info",
  ok: "text-ok",
  outline: "text-foreground",
  purple: "text-purple",
  warn: "text-warn",
};

type Mode = {
  /**
   * `chip` a square outlined chip; `bracket` the word in brackets, as a terminal's status column prints it; `lead` plain
   * text in its tone, medium weight, for a row's one fact; `aside` the same muted, under another fact.
   */
  readonly look?: "chip" | "bracket" | "lead" | "aside";
  /** Read by a screen reader before the word, never drawn. */
  readonly srPrefix?: string | undefined;
  /** A second fact after a thin rule, in the same text: `node asleep`. */
  readonly detail?: string | null | undefined;
};

/**
 * A state as a word in its tone, its icon before it. A long word is cut to its column, the whole of it in its title
 * (or in `title`, when given).
 *
 * `from` is the look this tag replaced under a live update: the new tag rises as it fades in over the old one, which
 * fades out; `null` when nothing was there before. Give it only in the moments after a change, never on a first draw.
 */
export function StateTag({
  word,
  tone,
  icon = null,
  look = "chip",
  quiet = false,
  srPrefix,
  detail = null,
  from,
  title,
  className,
  ...props
}: StateLook &
  Mode & {
    readonly from?: StateLook | null | undefined;
  } & Omit<ComponentProps<"span">, "children">) {
  const mode = { detail, look, srPrefix };
  const tag = (
    <Tag
      {...mode}
      {...props}
      className={className}
      icon={icon}
      quiet={quiet}
      title={title}
      tone={tone}
      word={word}
    />
  );
  if (from === undefined) {
    return tag;
  }
  return (
    <span className="relative inline-flex max-w-full min-w-0">
      <span
        className="inline-flex max-w-full min-w-0 translate-y-0 transition-[opacity,translate] duration-(--motion-duration) ease-out starting:translate-y-1 starting:opacity-0"
        key={`${word}\u0000${tone}\u0000${quiet}`}
      >
        {tag}
      </span>
      {from === null ? null : (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 inline-flex max-w-full min-w-0 animate-chip-out"
        >
          <Tag {...mode} {...from} />
        </span>
      )}
    </span>
  );
}

function Tag({
  word,
  tone,
  icon: Icon = null,
  look,
  quiet = false,
  srPrefix,
  detail,
  title,
  className,
  ...props
}: StateLook & Required<Pick<Mode, "look">> & Omit<Mode, "look"> & ComponentProps<"span">) {
  const body = (
    <>
      {Icon === null ? null : (
        <Icon
          aria-hidden="true"
          className={look === "lead" || look === "aside" ? "size-3 shrink-0" : undefined}
        />
      )}
      <Tip text={title === undefined ? word : undefined}>
        <span className="truncate">
          {srPrefix === undefined ? null : <span className="sr-only">{srPrefix}</span>}
          {word}
        </span>
      </Tip>
      {detail === null || detail === undefined ? null : (
        <span className="shrink-0 border-border border-l pl-1">{detail}</span>
      )}
    </>
  );
  if (look === "lead" || look === "aside") {
    return (
      <Tip text={title}>
        <span
          {...props}
          className={cn(
            "inline-flex max-w-full min-w-0 items-center gap-1 text-xs",
            look === "lead" && "font-medium",
            look === "aside" || quiet ? "text-muted-foreground" : LINE_TONE[tone],
            className,
          )}
        >
          {body}
        </span>
      </Tip>
    );
  }
  if (look === "bracket") {
    return (
      <Badge
        {...props}
        className={cn(BRACKET_TAG, "max-w-full", className)}
        title={title}
        variant={quiet || tone === "outline" ? "ghost" : tone}
      >
        {body}
      </Badge>
    );
  }
  return (
    <Badge
      {...props}
      className={cn("max-w-full bg-transparent", className)}
      title={title}
      variant={quiet ? "outline" : tone}
    >
      {body}
    </Badge>
  );
}
