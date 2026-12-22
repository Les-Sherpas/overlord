import { useNavigate, useRouter, useSearch } from "@tanstack/react-router";
import { useEffect, useRef } from "react";

/** The row whose panel a list page shows, named by the search param the route keeps it in. */
type PanelRoute = {
  /** The row whose panel is open, by its key; null when none is. */
  readonly shown: string | null;
  /** The page with the row `key`'s panel open, as a link. */
  readonly hrefOf: (key: string) => string;
  /** Opens the row `key`'s panel; null closes it. */
  readonly show: (key: string | null) => void;
};

type Search = Record<string, unknown>;

/**
 * A row's panel in the URL's search param `param`, so a row's panel is a link and Back closes it. Opening pushes an
 * entry; another row's panel replaces it. Closing steps back over that push only if the underlying list has not
 * changed. Otherwise it removes the panel from the current URL, keeping the later list edits.
 */
export function usePanelSearch(param: string): PanelRoute {
  const router = useRouter();
  const navigate = useNavigate();
  const search: Search = useSearch({ strict: false });
  const raw = search[param];
  const shown = typeof raw === "string" ? raw : null;
  const openedFrom = useRef<{ readonly href: string; readonly panelIndex: number } | null>(null);
  useEffect(() => {
    if (shown === null) {
      openedFrom.current = null;
    }
  }, [shown]);
  const at = (key: string | null) => (prev: Search) => ({ ...prev, [param]: key ?? undefined });
  return {
    hrefOf: (key) => router.buildLocation({ search: at(key), to: "." }).href,
    show: (key) => {
      const index = router.history.location.state.__TSR_index;
      if (key === null) {
        const from = openedFrom.current;
        openedFrom.current = null;
        if (
          from !== null &&
          index === from.panelIndex &&
          router.buildLocation({ search: at(null), to: "." }).href === from.href
        ) {
          router.history.back();
          return;
        }
      } else if (shown === null) {
        openedFrom.current = {
          href: router.buildLocation({ search: at(null), to: "." }).href,
          panelIndex: index + 1,
        };
      }
      void navigate({ replace: key === null || shown !== null, search: at(key), to: "." });
    },
    shown,
  };
}
