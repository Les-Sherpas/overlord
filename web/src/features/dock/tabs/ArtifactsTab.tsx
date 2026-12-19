import { artifactsQuery } from "@overlord/api/artifacts/api";
import { entryOf } from "@overlord/core/artifacts/entries";
import { useQuery } from "@tanstack/react-query";
import { ArtifactDocument } from "@/features/artifacts/ArtifactDocument";
import { ArtifactPanel } from "@/features/artifacts/ArtifactPanel";
import { useDock } from "../DockProvider";

/**
 * The Artifacts tab's body: the dock's one artifact, once one was opened. Only a lavish artifact is framed; any other
 * kind is read off its files. An id the list does not name (yet) goes to the framed panel, which says so if it is gone.
 */
export function ArtifactsTab() {
  const { project, state } = useDock();
  const list = useQuery(artifactsQuery(project));
  const id = state.artifact;
  if (id === null) {
    return null;
  }
  const view = list.data?.find((a) => a.id === id);
  if (view === undefined || view.kind === "lavish") {
    return <ArtifactPanel artifactId={id} key={id} project={project} />;
  }
  return <ArtifactDocument entry={entryOf(view)} key={id} />;
}
