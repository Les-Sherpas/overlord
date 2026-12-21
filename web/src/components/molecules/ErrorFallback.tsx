import { messageOf } from "@overlord/api/errors";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";

/** What replaces a page that could not be drawn: a heading, the message (overlordd's own words for a refused read) and a retry. */
export function ErrorFallback({
  error,
  onRetry,
  retrying = false,
  title = "This page failed to load",
}: {
  readonly error: unknown;
  readonly onRetry: () => void;
  readonly retrying?: boolean;
  readonly title?: string;
}) {
  return (
    <div className="flex flex-col items-start gap-3 py-6">
      <h1 className="font-medium text-lg">{title}</h1>
      <ErrorLine muted>{messageOf(error)}</ErrorLine>
      <Button disabled={retrying} onClick={onRetry} size="dense" variant="outline">
        Try again
      </Button>
    </div>
  );
}
