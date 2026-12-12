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
 * entry; another row's panel replaces it; closing steps back over the push, so Back never lands on a copy of the page,
 * or replaces when the page was entered with the panel open (a link).
 */
export function usePanelSearch(param: string): PanelRoute {
  const router = useRouter();
  const navigate = useNavigate();
  const search: Search = useSearch({ strict: false });
  const raw = search[param];
  const shown = typeof raw === "string" ? raw : null;
  // Whether this visit pushed the open panel's entry.
  const pushed = useRef(false);
  useEffect(() => {
    if (shown === null) {
      pushed.current = false;
    }
  }, [shown]);
  const at = (key: string | null) => (prev: Search) => ({ ...prev, [param]: key ?? undefined });
  return {
    hrefOf: (key) => router.buildLocation({ search: at(key), to: "." }).href,
    show: (key) => {
      if (key === null && pushed.current) {
        pushed.current = false;
        router.history.back();
        return;
      }
      if (key !== null && shown === null) {
        pushed.current = true;
      }
      void navigate({ replace: key === null || shown !== null, search: at(key), to: "." });
    },
    shown,
  };
}
