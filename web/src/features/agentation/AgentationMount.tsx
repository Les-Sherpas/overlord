import { lazy, Suspense } from "react";
import { endpointFor, IDENTIFYING_ATTRIBUTES } from "./agentationClient";
import { useAgentationOn } from "./useAgentationOn";

/** Loaded only once the flag is on: the toolbar is most of a megabyte. */
const Agentation = lazy(() => import("agentation").then((m) => ({ default: m.Agentation })));

/**
 * The Agentation toolbar, once at the app root while the workspace's `agentation` flag is on: click an element of the
 * panel and leave a note, which goes to overlordd's proxy for `project` and from there to the agentation server the
 * main session reads. Flag off: nothing is mounted and the bundle is never fetched.
 */
export function AgentationMount({ project }: { readonly project: string }) {
  if (!useAgentationOn(project)) {
    return null;
  }
  return (
    <Suspense fallback={null}>
      <Agentation endpoint={endpointFor(project)} identifyingAttributes={IDENTIFYING_ATTRIBUTES} />
    </Suspense>
  );
}
