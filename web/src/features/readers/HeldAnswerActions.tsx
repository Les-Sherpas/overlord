import { Button } from "@/components/atoms/Button";
import { resolveLocalHeldAnswer, useLocalHeldAnswer } from "./heldAnswers";

/** Secondary Undo while the main work slot is occupied. Clears keep their controls in the workspace work surface. */
export function HeldAnswerActions({ place }: { readonly place: "dock" | "work" }) {
  const answer = useLocalHeldAnswer();
  if (answer === null || (answer.surviveDockClose === true) !== (place === "work")) {
    return null;
  }
  return (
    <div className="flex shrink-0 flex-wrap items-center gap-2 rounded-lg border border-border bg-card px-3 py-2">
      <p className="min-w-0 flex-1 wrap-anywhere text-muted-foreground text-xs" role="status">
        {answer.undoTitle ?? "Answer pending"} · {answer.label}
      </p>
      <Button
        onClick={() => resolveLocalHeldAnswer(answer, "cancel")}
        size="dense"
        variant="outline"
      >
        Undo answer
      </Button>
      <Button onClick={() => resolveLocalHeldAnswer(answer, "accept")} size="dense" variant="ghost">
        Send now
      </Button>
    </div>
  );
}
