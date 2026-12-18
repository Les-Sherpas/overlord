import type { BlockerJson } from "@overlord/api/client/types.gen";
import { BlockerRow } from "./BlockerRow";

/** What holds the workspace's tasks, as the Blockers button's list: every card and link, oldest first, one row each; the button is drawn only while there is one. */
export function BlockersList({
  blockers,
  main,
  now,
  project,
}: {
  readonly blockers: readonly BlockerJson[];
  /** The main session a card's remedy asks; null while the workspace has none. */
  readonly main: string | null;
  readonly now: number;
  readonly project: string;
}) {
  return (
    <ul className="flex min-w-0 flex-col">
      {blockers.map((blocker) => (
        <BlockerRow blocker={blocker} key={blocker.id} main={main} now={now} project={project} />
      ))}
    </ul>
  );
}
