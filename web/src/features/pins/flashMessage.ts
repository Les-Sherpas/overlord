import { flashRow } from "@/features/chat/flash";
import { userScrolls } from "@/features/chat/useStickToBottom";
import { revealRow } from "@/features/chat/useTranscriptWindow";
import { scrollBehavior } from "@/lib/motion";

const FIND_EVERY_MS = 100;
const FIND_FOR_MS = 4000;

/** Scrolls to the message `key` and flashes it once the chat that opened has drawn it; gives up after a few seconds. */
export function flashMessage(key: string, waited = 0): void {
  const row = revealRow("data-cite-key", key);
  if (row === null) {
    if (waited < FIND_FOR_MS) {
      window.setTimeout(() => flashMessage(key, waited + FIND_EVERY_MS), FIND_EVERY_MS);
    }
    return;
  }
  const log = row.closest<HTMLElement>('[role="log"]');
  if (log !== null) {
    userScrolls(log);
  }
  row.scrollIntoView({ behavior: scrollBehavior(), block: "center" });
  flashRow(row);
}
