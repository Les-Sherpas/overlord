import { describedBy as joinIds, useFieldIds } from "@overlord/core/fieldIds";
import { cn } from "cn";
import type { ReactNode } from "react";

/** What a field hands its control so the label, the hint and the error are read with it. */
export type FieldControlAttrs = {
  readonly id: string;
  readonly "aria-describedby": string | undefined;
  readonly "aria-invalid": boolean;
  readonly "aria-required": true | undefined;
};

/**
 * A labelled control, its hint under it, then its error once there is one; the hint and the error describe the
 * control, and so does `describedBy` (another element of the caller's that explains it). A field is required unless
 * `optional`; `marked` also shows a required one's star (the screen reader hears it required, never the star). The
 * error is read with the control, never announced (a form says once what is wrong), unless `announced`: an error the
 * field's own button brought.
 */
export function Field({
  label,
  hint = null,
  error = null,
  optional = false,
  marked = false,
  disabled = false,
  announced = false,
  describedBy,
  className,
  children,
}: {
  readonly label: ReactNode;
  readonly hint?: ReactNode;
  readonly error?: string | null;
  readonly optional?: boolean;
  readonly marked?: boolean;
  /** The control takes no input: the label reads muted. */
  readonly disabled?: boolean;
  readonly announced?: boolean;
  readonly describedBy?: string | undefined;
  readonly className?: string;
  readonly children: (attrs: FieldControlAttrs) => ReactNode;
}) {
  const ids = useFieldIds({ error: error !== null, hint: hint !== null });
  return (
    <div className={cn("flex min-w-0 flex-col gap-1.5", className)}>
      <label
        className={cn(
          "font-medium text-pretty [overflow-wrap:anywhere]",
          disabled && "text-muted-foreground",
        )}
        htmlFor={ids.id}
      >
        {label}
        {marked && !optional ? <span aria-hidden="true"> *</span> : null}
      </label>
      {children({
        "aria-describedby": joinIds(ids.describedBy, describedBy),
        "aria-invalid": error !== null,
        "aria-required": optional ? undefined : true,
        id: ids.id,
      })}
      {hint === null ? null : (
        <p className="text-pretty text-muted-foreground text-xs" id={ids.hintId}>
          {hint}
        </p>
      )}
      {error === null ? null : (
        <p
          className="text-pretty text-destructive text-xs"
          id={ids.errorId}
          role={announced ? "alert" : undefined}
        >
          {error}
        </p>
      )}
    </div>
  );
}
