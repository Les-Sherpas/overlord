import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type DashboardItem, itemCitation, itemQueueKey } from "@overlord/core/dashboard/items";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { CheckIcon, QuoteIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { useDock } from "@/features/dock/DockProvider";
import { useCiteInMain } from "@/lib/cite/useCiteInMain";

/**
 * Cite on a question, an approval or a dashboard card: the item goes to the main session's composer as a citation, the
 * same as typing `%` and picking it. With the chat off screen the citation waits for it and the page goes there; it
 * reads "Cited" while the citation waits unsent. Never disabled; with no main session yet it is not drawn.
 */
export function CiteItem({ item }: { readonly item: DashboardItem }) {
  const { project } = useDock();
  const vocab =
    useQuery({ ...snapshotQuery(project), select: (snapshot) => snapshot.vocab }).data ?? NO_VOCAB;
  const main = useCiteInMain();
  if (main === null) {
    return null;
  }
  const key = itemQueueKey(item);
  const cited = main.queued(key);
  const cite = (): void => {
    if (!cited) {
      main.cite(itemCitation(item), key);
    }
  };
  return (
    <Button
      aria-label={`${cited ? "Cited" : "Cite"} %${item.ref}: ${item.title}`}
      aria-pressed={cited}
      className="shrink-0 border-transparent bg-transparent text-muted-foreground"
      onClick={cite}
      size="inline"
      title={
        cited
          ? "Cited in the next message; remove it from the composer to undo"
          : `Cite in the ${word(vocab, "main-session")}'s chat`
      }
      variant="ghost"
    >
      {cited ? <CheckIcon aria-hidden="true" /> : <QuoteIcon aria-hidden="true" />}
      {cited ? "Cited" : "Cite"}
    </Button>
  );
}
