import { lensQuery } from "@overlord/api/lenses/query";
import { useQuery } from "@tanstack/react-query";
import { useAgentationOn } from "@/features/agentation/useAgentationOn";
import type { LensHost } from "./LensBody";
import { LensFrame } from "./LensFrame";

/** What stands where a lens was drawn once its owner removed it. */
export function LensGone({ className }: { readonly className?: string }) {
  return <p className={className ?? "text-muted-foreground text-xs"}>Lens removed</p>;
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
  const lens = useQuery(lensQuery(project, id)).data;
  const annotate = useAgentationOn(project);
  if (lens === undefined) {
    return null;
  }
  return lens === null ? (
    <LensGone />
  ) : (
    <LensFrame annotate={annotate} host={host} lens={lens} project={project} />
  );
}
