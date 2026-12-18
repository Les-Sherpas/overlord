import { type ErrorComponentProps, useRouter } from "@tanstack/react-router";
import { ErrorFallback } from "@/components/molecules/ErrorFallback";

/**
 * What a route draws when its loader's read fails or its render throws: a retry that re-runs the match, instead of
 * React unmounting the whole tree on a blank page.
 */
export function RouteError({ error, reset }: ErrorComponentProps) {
  const router = useRouter();
  return (
    <ErrorFallback
      error={error}
      onRetry={() => {
        reset();
        void router.invalidate();
      }}
    />
  );
}

/** A page that is still loading: the shell stays drawn, so the wait has somewhere to show. */
export function RoutePending() {
  return <p className="py-6 text-muted-foreground text-sm">Loading…</p>;
}

/**
 * A page whose read has no data yet: still loading, or failed with a retry. Drawn by the page in its own place rather
 * than thrown to the route, so the next good read of the same query (the shell's poll, or the page's own) draws the
 * page without anyone pressing Try again.
 */
export function QueryWait({
  query,
}: {
  readonly query: {
    readonly error: unknown;
    readonly isFetching: boolean;
    readonly refetch: () => unknown;
  };
}) {
  if (query.error === null) {
    return <RoutePending />;
  }
  return (
    <ErrorFallback
      error={query.error}
      onRetry={() => {
        void query.refetch();
      }}
      retrying={query.isFetching}
    />
  );
}
