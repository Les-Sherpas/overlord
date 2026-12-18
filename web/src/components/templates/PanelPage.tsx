import type { AskJson } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { dropSettledDrafts } from "@overlord/core/asks/drafts";
import { Ctx, type PanelLink, type Prompt } from "@overlord/core/panel/context";
import { type ReactNode, useEffect, useState } from "react";
import { usePanelActions } from "../../lib/panelActions";
import { PromptDialog } from "../organisms/PromptDialog";

/**
 * What every workspace list page shares: the context its rows and sections read (the workspace's words, the actions
 * and their toasts, links to other pages, `openAsk`) and the prompt dialog an action asks through. An ask is never
 * answered here: `openAsk`, which the asks feature supplies (`WorkspacePage`), points at it in the Questions list. A
 * page given `asks` also forgets the drafts of asks settled since.
 */
export function PanelPage({
  project,
  vocab,
  asks,
  open,
  hrefOf,
  openAsk,
  children,
}: {
  readonly project: string;
  readonly vocab: Vocab;
  /** Every ask the snapshot holds, on a page that lists them: an ask missing from it is answered already. */
  readonly asks?: readonly AskJson[];
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly openAsk: (ask: AskJson) => void;
  readonly children: ReactNode;
}) {
  const act = usePanelActions(project);
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  useEffect(() => {
    if (asks !== undefined) {
      dropSettledDrafts(project, asks);
    }
  }, [project, asks]);
  return (
    <Ctx value={{ act, hrefOf, open, openAsk, project, prompt: setPrompt, vocab }}>
      {children}
      {prompt === null ? null : (
        <PromptDialog act={act} onClose={() => setPrompt(null)} prompt={prompt} />
      )}
    </Ctx>
  );
}
