import { useNavigate, useRouterState } from "@tanstack/react-router";
import { useCallback } from "react";
import { useHotkeys } from "react-hotkeys-hook";

/**
 * Opens the settings page on `project`, from anywhere: what the rail's Settings item, the footer's menu and `⌘,` /
 * `Ctrl+,` call. A push, so Back returns to the page it left; on the settings page itself it does nothing.
 */
export function useOpenSettings(project: string): () => void {
  const navigate = useNavigate();
  const onSettings = useRouterState({ select: (s) => s.location.pathname === "/settings" });
  const open = useCallback(() => {
    if (!onSettings) {
      void navigate({ search: { project }, to: "/settings" });
    }
  }, [navigate, onSettings, project]);
  // From anywhere, a field too: ⌘ on a Mac, Ctrl elsewhere, either on any. The hook joins the keys on `delimiter` and
  // splits them again, and `,` is the key itself here, so they join on `|`.
  useHotkeys(["meta+,", "ctrl+,"], open, {
    delimiter: "|",
    enableOnContentEditable: true,
    enableOnFormTags: true,
    preventDefault: true,
    useKey: true,
  });
  return open;
}
