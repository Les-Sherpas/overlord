import { LiveLensFrame } from "@/features/lenses/LiveLensFrame";

/** A pinned message's lens under its row in the Pins list: the live frame, so its buttons and script stay alive there. */
export function PinnedLens({ id, project }: { readonly id: string; readonly project: string }) {
  return <LiveLensFrame className="max-h-80" id={id} project={project} />;
}
