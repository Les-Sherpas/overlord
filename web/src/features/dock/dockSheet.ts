import { useMemo } from "react";
import { useDockLayoutOrNull } from "@/features/dock/DockProvider";

/** What a page needs to know of the dock's sheet: whether it is shut over the page, and whether an element is inside it. */
export type DockSheet = {
  readonly shut: boolean;
  readonly holds: (element: Element) => boolean;
};

const holds = (element: Element) => element.closest("[data-dock]") !== null;

/** The dock's sheet as the page under it sees it; never shut outside the shell or while the dock sits beside the page. */
export function useDockSheet(): DockSheet {
  const dock = useDockLayoutOrNull();
  const shut = dock !== null && dock.mode === "sheet" && !dock.visible;
  return useMemo(() => ({ holds, shut }), [shut]);
}
