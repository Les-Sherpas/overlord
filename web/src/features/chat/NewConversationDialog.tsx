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
import { composerText } from "./composer.i18n";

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
          <AlertDialogTitle>{composerText("newTitle", { session })}</AlertDialogTitle>
          <AlertDialogDescription>
            {composerText("newBody", { session, ticket: ticket ?? "" })}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{composerText("cancel")}</AlertDialogCancel>
          <Button onClick={confirm}>{composerText("startNewButton")}</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
