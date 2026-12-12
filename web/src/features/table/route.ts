import type { PanelLink } from "@overlord/core/panel/context";
import { readView, type View, type ViewSearch, writeView } from "@overlord/core/table/view";
import { useNavigate, useRouter } from "@tanstack/react-router";

/**
 * What a table page's route hands its page: the view its search params name, a view change written back to them (a
 * replace, so a view is a link without a history entry per keystroke), and a panel link as an href and as a navigation.
 */
export function useTableRoute(search: ViewSearch, defaults: View) {
  const router = useRouter();
  const navigate = useNavigate();
  return {
    hrefOf: (link: PanelLink) => router.buildLocation(link).href,
    onView: (view: View) =>
      void navigate({
        replace: true,
        search: (prev) => ({ ...prev, ...writeView(view, defaults) }),
        to: ".",
      }),
    open: (link: PanelLink) => void router.navigate(link),
    view: readView(search, defaults),
  };
}
