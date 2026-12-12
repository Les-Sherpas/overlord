import { useFieldIds } from "@overlord/core/fieldIds";
import type { ReactNode } from "react";

/** What a field hands its control so the label, the hint and the error are read with it. */
export type ControlAttrs = {
  readonly id: string;
  readonly "aria-describedby": string | undefined;
  readonly "aria-invalid": boolean;
  readonly "aria-required": true | undefined;
};

/** A labelled control over its hint, with the error under it once there is one; both describe the control. A field is
 * required unless `optional`. */
export function Field({
  label,
  hint,
  error,
  optional = false,
  children,
}: {
  readonly label: ReactNode;
  readonly hint?: ReactNode;
  readonly error: string | null;
  readonly optional?: boolean;
  readonly children: (attrs: ControlAttrs) => ReactNode;
}) {
  const ids = useFieldIds({ error: error !== null, hint: hint !== undefined });
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex flex-col gap-0.5">
        <label className="font-medium" htmlFor={ids.id}>
          {label}
        </label>
        {hint === undefined ? null : (
          <p className="font-sans text-muted-foreground text-pretty" id={ids.hintId}>
            {hint}
          </p>
        )}
      </div>
      {children({
        "aria-describedby": ids.describedBy,
        "aria-invalid": error !== null,
        "aria-required": optional ? undefined : true,
        id: ids.id,
      })}
      {error === null ? null : (
        <p className="text-pretty text-destructive" id={ids.errorId}>
          {error}
        </p>
      )}
    </div>
  );
}
