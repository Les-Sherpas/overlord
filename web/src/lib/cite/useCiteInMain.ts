import type { Citation } from "@overlord/core/chat/cite";
import { useNavigate } from "@tanstack/react-router";
import { useDock } from "@/features/dock/DockProvider";

/** Citing into the main session's composer: what Cite on a card, a question, a note and a plugin row share. */
export type CiteInMain = {
  /** Whether the main session's chat is on screen, its composer taking a citation at once. */
  readonly here: boolean;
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
    here: channel !== undefined,
    queued: (key) => channel?.queued.has(key) === true,
  };
}
