import type { Builtins } from "@overlord/core/chat/useBuiltins";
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

/**
 * The warning before the session's conversation opens in a terminal (`omp -r`): the session stays live, so two omp
 * processes would write one session file.
 */
export function ResumeDialog({
  session,
  resume,
}: {
  readonly session: string;
  readonly resume: Builtins["resume"];
}) {
  return (
    <AlertDialog onOpenChange={resume.setOpen} open={resume.open}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Resume {session}'s conversation in a terminal?</AlertDialogTitle>
          <AlertDialogDescription>
            {session} is still live. Two omp processes writing one conversation can corrupt it: type
            in the terminal only while {session} runs no turn, and do not prompt {session} here
            meanwhile.
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button onClick={resume.confirm} variant="destructive">
            Open anyway
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
