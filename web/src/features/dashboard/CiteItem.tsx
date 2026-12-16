import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB } from "@overlord/api/vocab";
import { type DashboardItem, itemCitation, itemQueueKey } from "@overlord/core/dashboard/items";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { CheckIcon, QuoteIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useDock } from "@/features/dock/DockProvider";

/**
 * Cite on a question, an approval or a dashboard card: the item goes to the main session's composer as a citation, the
 * same as typing `%` and picking it. With the chat off screen the citation waits for it and the page goes there; it
 * reads "Cited" while the citation waits unsent. Never disabled; with no main session yet it is not drawn.
 */
export function CiteItem({ item }: { readonly item: DashboardItem }) {
  const { citeChannels, main, project, queueCite } = useDock();
  const vocab =
    useQuery({ ...snapshotQuery(project), select: (snapshot) => snapshot.vocab }).data ?? NO_VOCAB;
  const navigate = useNavigate();
  if (main === null) {
    return null;
  }
  const channel = citeChannels.get(main);
  const key = itemQueueKey(item);
  const cited = channel?.queued.has(key) === true;
  const cite = (): void => {
    if (cited) {
      return;
    }
    if (channel !== undefined) {
      channel.cite(itemCitation(item), key);
    } else {
      queueCite(main, itemCitation(item), key);
      void navigate({ search: { project }, to: "/" });
    }
  };
  return (
    <Button
      aria-label={`${cited ? "Cited" : "Cite"} %${item.ref}: ${item.title}`}
      aria-pressed={cited}
      className="shrink-0 border-transparent bg-transparent text-muted-foreground"
      onClick={cite}
      size="xs"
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
