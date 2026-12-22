import { lensQuery } from "@overlord/api/lenses/query";
import { useQuery } from "@tanstack/react-query";
import { Button } from "@/components/atoms/Button";
import { useAgentationOn } from "@/features/agentation/useAgentationOn";
import type { LensHost } from "./LensBody";
import { LensFrame } from "./LensFrame";

/** What stands where a lens was drawn once its owner removed it. */
export function LensGone({ className }: { readonly className?: string }) {
  return <p className={className ?? "text-muted-foreground text-xs"}>Lens removed</p>;
}

/** An initial read still waiting for a lens, or needing a retry. Neither means it was removed. */
export function LensReadStatus({
  failed,
  onRetry,
}: {
  readonly failed: boolean;
  readonly onRetry: () => void;
}) {
  if (!failed) {
    return (
      <p className="text-muted-foreground text-xs" role="status">
        Loading lens…
      </p>
    );
  }
  return (
    <div className="flex flex-wrap items-center gap-2 text-xs">
      <p className="text-destructive" role="alert">
        Could not load the lens.
      </p>
      <Button onClick={onRetry} size="inline" variant="outline">
        Retry
      </Button>
    </div>
  );
}

/**
 * Lens `id` as it is now, in its frame, for a place that holds only the id (a question's row, a pin): read live, so a
 * lens its session set again redraws, and one removed says so.
 */
export function LiveLensFrame({
  host,
  id,
  project,
}: {
  readonly host: LensHost;
  readonly id: string;
  readonly project: string;
}) {
  const { data: lens, isError, refetch } = useQuery(lensQuery(project, id));
  const annotate = useAgentationOn(project);
  if (lens === undefined) {
    return <LensReadStatus failed={isError} onRetry={() => void refetch()} />;
  }
  return lens === null ? (
    <LensGone />
  ) : (
    <LensFrame annotate={annotate} host={host} lens={lens} project={project} />
  );
}
