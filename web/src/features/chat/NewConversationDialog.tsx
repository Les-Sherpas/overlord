import type { NewConversation } from "@overlord/core/chat/useNewConversation";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";

/** The yes a `/new` waits on when the session holds a ticket: its agent starts over without that ticket's context. */
export function NewConversationDialog({
  session,
  newConversation,
}: {
  readonly session: string;
  readonly newConversation: NewConversation;
}) {
  const { confirm, confirming, setConfirming, ticket } = newConversation;
  return (
    <AlertDialog onOpenChange={setConfirming} open={confirming}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Start a new conversation with {session}?</AlertDialogTitle>
          <AlertDialogDescription>
            {session} loses its context for {ticket}: it starts over from its brief.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button onClick={confirm}>Start new</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
