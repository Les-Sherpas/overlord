import type { BlockerJson } from "@overlord/api/client/types.gen";
import { BlockerRow } from "./BlockerRow";

/** What holds the workspace's tasks, as the Blockers button's list: every card and link, oldest first, one row each. */
export function BlockersList({
  blockers,
  now,
  project,
}: {
  readonly blockers: readonly BlockerJson[];
  readonly now: number;
  readonly project: string;
}) {
  if (blockers.length === 0) {
    return <p className="px-3 py-4 text-sm text-muted-foreground">Nothing is blocked.</p>;
  }
  return (
    <ul className="flex min-w-0 flex-col">
      {blockers.map((blocker) => (
        <BlockerRow blocker={blocker} key={blocker.id} now={now} project={project} />
      ))}
    </ul>
  );
}
