import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { artifactsText } from "./artifacts.i18n";

/** How long the first press stays armed before the button goes back to "End review". */
export const END_REVIEW_CONFIRM_MS = 4000;

/**
 * End review, in two presses: the first turns the button into "End review?" in the destructive tone, the second ends the
 * review. It goes back after `END_REVIEW_CONFIRM_MS` or when focus leaves it; while `pending` it says "Ending…". Ending cannot be
 * undone from the viewer: only the artifact's author reopens it.
 */
export function EndReviewButton({
  pending,
  onEnd,
}: {
  readonly pending: boolean;
  readonly onEnd: () => void;
}) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) {
      return;
    }
    const timer = window.setTimeout(() => setArmed(false), END_REVIEW_CONFIRM_MS);
    return () => window.clearTimeout(timer);
  }, [armed]);
  let words = artifactsText("endReview");
  if (pending) {
    words = artifactsText("ending");
  } else if (armed) {
    words = artifactsText("endReviewConfirm");
  }
  const variant = armed ? "destructive" : "ghost";
  return (
    <Button
      disabled={pending}
      onBlur={() => setArmed(false)}
      onClick={() => {
        if (armed) {
          setArmed(false);
          onEnd();
        } else {
          setArmed(true);
        }
      }}
      size="sm"
      variant={variant}
    >
      {words}
    </Button>
  );
}
