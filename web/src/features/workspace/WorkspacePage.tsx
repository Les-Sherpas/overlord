import type { ComponentProps } from "react";
import { PanelPage } from "@/components/templates/PanelPage";
import { openQuestionsAt } from "@/features/questions/questionsMenu";

/** A workspace list page (`PanelPage`) whose asks open in the page head's Questions list, where they are answered. */
export function WorkspacePage(props: Omit<ComponentProps<typeof PanelPage>, "openAsk">) {
  return <PanelPage {...props} openAsk={(ask) => openQuestionsAt(ask.id)} />;
}
