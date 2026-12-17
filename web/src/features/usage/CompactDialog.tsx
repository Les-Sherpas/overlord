import type { Compact } from "@overlord/core/chat/useCompact";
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
import { usageText } from "./usage.i18n";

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
          <AlertDialogTitle>{usageText("compactQuestion", { session })}</AlertDialogTitle>
          <AlertDialogDescription>
            {usageText("compactWhat")}
            {ask === null || ask === "" ? null : usageText("compactKeeps", { ask })}
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{usageText("cancel")}</AlertDialogCancel>
          <Button onClick={confirm}>{usageText("summarise")}</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
