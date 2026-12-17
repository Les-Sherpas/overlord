import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB } from "@overlord/api/vocab";
import type { Citation } from "@overlord/core/chat/cite";
import { type DashboardItem, itemCitation, itemQueueKey } from "@overlord/core/dashboard/items";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { CheckIcon, QuoteIcon } from "lucide-react";
import { Button } from "@/components/ui/button";
import { useDock } from "@/features/dock/DockProvider";
import { dashboardText } from "./dashboard.i18n";

/** Citing into the main session's composer: what the dashboard's Cite and a plugin row's `cite` share. */
export type CiteInMain = {
  /** Whether a citation queued under `key` waits unsent in the main session's composer. */
  readonly queued: (key: string) => boolean;
  /** Puts `citation` in the composer under `key`; with the chat off screen it waits for it and the page goes there. */
  readonly cite: (citation: Citation, key: string) => void;
};

/** The main session's cite, or null while the workspace has no main session. */
export function useCiteInMain(): CiteInMain | null {
  const { citeChannels, main, project, queueCite } = useDock();
  const navigate = useNavigate();
  if (main === null) {
    return null;
  }
  const channel = citeChannels.get(main);
  return {
    cite: (citation, key) => {
      if (channel !== undefined) {
        channel.cite(citation, key);
      } else {
        queueCite(main, citation, key);
        void navigate({ search: { project }, to: "/" });
      }
    },
    queued: (key) => channel?.queued.has(key) === true,
  };
}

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
      aria-label={dashboardText(cited ? "citedLabel" : "citeLabel", {
        ref: item.ref,
        title: item.title,
      })}
      aria-pressed={cited}
      className="shrink-0 border-transparent bg-transparent text-muted-foreground"
      onClick={cite}
      size="xs"
      title={
        cited
          ? dashboardText("citedHint")
          : dashboardText("citeIn", { main: word(vocab, "main-session") })
      }
      variant="ghost"
    >
      {cited ? <CheckIcon aria-hidden="true" /> : <QuoteIcon aria-hidden="true" />}
      {dashboardText(cited ? "cited" : "cite")}
    </Button>
  );
}
