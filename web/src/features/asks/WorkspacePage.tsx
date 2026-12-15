import type { ComponentProps } from "react";
import { PanelPage } from "@/components/panel/PanelPage";
import { AskDialog } from "./AskDialog";

/** A workspace list page (`PanelPage`) whose asks open in this feature's ask dialog. */
export function WorkspacePage(props: Omit<ComponentProps<typeof PanelPage>, "askDialog">) {
  return <PanelPage {...props} askDialog={AskDialog} />;
}
