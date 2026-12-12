import { ArtifactPanel } from "@/features/artifacts/ArtifactPanel";
import { useDock } from "../DockProvider";

/** The Artifacts tab's body: the dock's one artifact, once one was opened. */
export function ArtifactsTab() {
  const { project, state } = useDock();
  return state.artifact === null ? null : (
    <ArtifactPanel artifactId={state.artifact} key={state.artifact} project={project} />
  );
}
