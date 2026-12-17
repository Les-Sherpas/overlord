import { messageOf } from "@overlord/api/errors";
import { type ErrorComponentProps, useRouter } from "@tanstack/react-router";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import { kitText } from "./kit.i18n";

/** A page that could not be drawn: the message (overlordd's own words for a refused read) and a retry. */
function Failed({
  error,
  onRetry,
  retrying = false,
}: {
  readonly error: unknown;
  readonly onRetry: () => void;
  readonly retrying?: boolean;
}) {
  return (
    <div className="flex flex-col items-start gap-3 py-6">
      <h1 className="font-medium text-lg">{kitText("pageFailed")}</h1>
      <ErrorLine muted>{messageOf(error)}</ErrorLine>
      <Button disabled={retrying} onClick={onRetry} size="sm" variant="outline">
        {kitText("tryAgain")}
      </Button>
    </div>
  );
}

/**
 * What a route draws when its loader's read fails or its render throws: a retry that re-runs the match, instead of
 * React unmounting the whole tree on a blank page.
 */
export function RouteError({ error, reset }: ErrorComponentProps) {
  const router = useRouter();
  return (
    <Failed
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
  return <p className="py-6 text-muted-foreground text-sm">{kitText("loadingPage")}</p>;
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
    <Failed
      error={query.error}
      onRetry={() => {
        void query.refetch();
      }}
      retrying={query.isFetching}
    />
  );
}
