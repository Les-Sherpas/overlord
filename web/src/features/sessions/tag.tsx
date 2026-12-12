import { type StateShape, stateTone } from "@overlord/core/sessions/tag";
import { ClockIcon, HandIcon, type LucideIcon } from "lucide-react";
import { Badge } from "@/components/ui/badge";

/** The icon each of the two tags that wait reads by. */
const WAIT_ICONS: Readonly<Record<string, LucideIcon>> = {
  blocked: HandIcon,
  waiting: ClockIcon,
};

/**
 * A ticket's state tag as a chip: square, small and outlined. A long old free-text state is cut to its column, the whole
 * of it in its title. A held state (`SubjectRow.held`) reads grey, whatever its words: nothing updates it. `waiting` and
 * `blocked` carry an icon; what they wait on (`waitReason`) is the caller's to draw, under the chip.
 *
 * `from` is the shape this chip replaced under a live update: the new chip rises 4px as it fades in over the old one,
 * which fades out. It is only ever given for the moments after a change, never on a first draw.
 */
export function StateTag({
  tag,
  held = false,
  from,
}: {
  readonly tag: string;
  readonly held?: boolean;
  readonly from?: StateShape | undefined;
}) {
  const chip = <Chip held={held} tag={tag} />;
  if (from === undefined) {
    return chip;
  }
  return (
    <span className="relative inline-flex max-w-full min-w-0">
      <span
        className="inline-flex max-w-full min-w-0 translate-y-0 transition-[opacity,translate] duration-(--motion-duration) ease-out starting:translate-y-1 starting:opacity-0"
        key={`${tag}\u0000${held}`}
      >
        {chip}
      </span>
      {from.tag === undefined ? null : (
        <span
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 inline-flex max-w-full min-w-0 animate-chip-out"
        >
          <Chip held={from.held} tag={from.tag} />
        </span>
      )}
    </span>
  );
}

function Chip({ tag, held }: { readonly tag: string; readonly held: boolean }) {
  const Icon = (Object.hasOwn(WAIT_ICONS, tag) ? WAIT_ICONS[tag] : undefined) ?? null;
  return (
    <Badge className="max-w-full bg-transparent" variant={held ? "outline" : stateTone(tag)}>
      {Icon === null ? null : <Icon aria-hidden="true" />}
      <span className="truncate" title={tag}>
        {tag}
      </span>
    </Badge>
  );
}
