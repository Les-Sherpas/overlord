import type { FrameRect, Picked } from "@overlord/core/artifacts/kit/messages";
import { MessageSquarePlusIcon } from "lucide-react";
import { type ComponentProps, lazy, Suspense } from "react";
import { Toggle } from "@/components/atoms/Toggle";
import { Tip } from "@/components/atoms/Tooltip";

/** An element picked in a mockup's frame, with the frame's box in the window when it was. */
export type MockupPick = { readonly frameRect: FrameRect; readonly picked: Picked };

/** Loaded on the first pick only: it pulls in the agentation bundle, which a panel with the flag off never fetches. */
const MockupAnnotationPopup = lazy(() =>
  import("./MockupAnnotationPopup").then((m) => ({ default: m.MockupAnnotationPopup })),
);

/** `MockupAnnotationPopup` (Agentation's comment popup at a mockup's picked element), loaded when first drawn. */
export function LazyMockupAnnotationPopup(props: ComponentProps<typeof MockupAnnotationPopup>) {
  return (
    <Suspense fallback={null}>
      <MockupAnnotationPopup {...props} />
    </Suspense>
  );
}

/** The "Annotate" switch beside a mockup's Cite element: pressed while an element click opens the comment popup. */
export function AnnotateToggle({
  pressed,
  onPressedChange,
  disabled,
}: {
  readonly pressed: boolean;
  readonly onPressedChange: (pressed: boolean) => void;
  readonly disabled?: boolean;
}) {
  return (
    <Tip text="Click an element of the mockup to leave a note for the agent">
      <Toggle
        aria-label="Annotate"
        disabled={disabled}
        onPressedChange={onPressedChange}
        pressed={pressed}
        size="row"
        variant="button"
      >
        <MessageSquarePlusIcon aria-hidden="true" />
        <span className="@max-[23rem]/row:hidden">Annotate</span>
      </Toggle>
    </Tip>
  );
}
