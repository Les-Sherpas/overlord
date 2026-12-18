import type { Todo } from "@overlord/api/client/types.gen";
import { COMMITTED_TITLES } from "@overlord/core/inbox/todoAge";
import { HandshakeIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";

/**
 * A todo the user committed to: they accepted what its sender asked of them, or said themself they would do it. `narrow` draws it
 * as its mark alone once the title cell it sits in (the `@container/title` around it) is narrower than 24rem, so it
 * never pushes past its column; its word stays for a screen reader and its tooltip says it.
 */
export function CommittedBadge({
  commitment,
  narrow = false,
}: {
  readonly commitment: NonNullable<Todo["commitment"]>;
  readonly narrow?: boolean;
}) {
  return (
    <Badge
      className={narrow ? "@max-sm/title:px-1.5" : undefined}
      title={`Committed: ${COMMITTED_TITLES[commitment]}`}
      variant="accent"
    >
      <HandshakeIcon aria-hidden="true" data-icon="inline-start" />
      <span className={narrow ? "@max-sm/title:sr-only" : undefined}>Committed</span>
    </Badge>
  );
}
