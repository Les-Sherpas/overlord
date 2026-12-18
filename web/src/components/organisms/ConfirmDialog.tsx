import type { ComponentProps, ReactNode } from "react";
import { Button } from "@/components/atoms/Button";
import { Spinner } from "@/components/atoms/Spinner";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/molecules/AlertDialog";

const BUSY = "aria-busy:cursor-progress aria-disabled:not-aria-busy:opacity-50";

/**
 * The question asked before an action that is hard to take back: a title, what the action does, optional extra
 * `children` under the description, a Cancel and the confirming button. Closing it any way but `onConfirm` is
 * `onOpenChange(false)`. `destructive` draws the confirming button in the danger tone; `pending` disables it while the
 * action runs: both buttons stay focusable, so focus never leaves the open dialog, and the dialog refuses to close until
 * it is done. `finalFocus` is where focus goes once it closes (the default is its opener).
 */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  children,
  cancelLabel = "Cancel",
  confirmLabel,
  destructive = false,
  pending = false,
  onConfirm,
  finalFocus,
  size = "default",
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly title: ReactNode;
  readonly description: ReactNode;
  readonly children?: ReactNode;
  readonly cancelLabel?: string;
  readonly confirmLabel: ReactNode;
  readonly destructive?: boolean;
  readonly pending?: boolean;
  readonly onConfirm: () => void;
  readonly finalFocus?: ComponentProps<typeof AlertDialogContent>["finalFocus"];
  readonly size?: "default" | "sm";
}) {
  return (
    <AlertDialog onOpenChange={(next) => (pending ? undefined : onOpenChange(next))} open={open}>
      <AlertDialogContent finalFocus={finalFocus} size={size}>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
          {children}
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel aria-disabled={pending} className={BUSY}>
            {cancelLabel}
          </AlertDialogCancel>
          <Button
            aria-busy={pending}
            className={BUSY}
            disabled={pending}
            focusableWhenDisabled
            onClick={onConfirm}
            variant={destructive ? "destructive" : "default"}
          >
            {pending ? <Spinner aria-hidden="true" /> : null}
            {confirmLabel}
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
