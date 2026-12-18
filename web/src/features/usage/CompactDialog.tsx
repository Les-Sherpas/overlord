import type { Compact } from "@overlord/core/chat/useCompact";
import { Button } from "@/components/atoms/Button";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/molecules/AlertDialog";

/** The yes a `/compact` waits on, naming what the summary keeps. */
export function CompactDialog({
  session,
  compact,
}: {
  readonly session: string;
  readonly compact: Compact;
}) {
  const { ask, confirm, setAsk } = compact;
  return (
    <AlertDialog onOpenChange={(next) => setAsk(next ? (ask ?? "") : null)} open={ask !== null}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Summarise {session}'s conversation?</AlertDialogTitle>
          <AlertDialogDescription>
            The conversation so far is replaced by a summary, which frees up room for the next
            turns.
            {ask === null || ask === "" ? null : ` The summary keeps: ${ask}`}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button onClick={confirm}>Summarise</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
