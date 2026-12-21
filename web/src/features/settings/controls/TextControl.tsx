import { describedBy } from "@overlord/core/fieldIds";
import type { ControlProps } from "@overlord/core/settings/control";
import { editable } from "@overlord/core/settings/control";
import { displayValue } from "@overlord/core/settings/rows";
import { keyboardOf, useTextField } from "@overlord/core/settings/textField";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { Tip } from "@/components/atoms/Tooltip";

/**
 * A free value: text, a whole number with its minimum, or a secret setting typed into a masked field and never shown.
 * Enter or Save writes it, Revert puts back the stored value; an emptied field gives the default back where the row
 * has one (its placeholder names it); an unchanged one writes nothing. A number that is not whole or is under its
 * minimum is refused here, before any write, with the reason tied to the field. The field starts again from the
 * stored value when it changes, and a secret's field empties once its write lands. `unnamed`: what an empty field is
 * shown as elsewhere (the workspace's key while it has no name), said as its placeholder.
 */
export function TextControl({
  row,
  write,
  reset,
  disabled,
  landed,
  describedBy: rowIds,
  unnamed,
}: ControlProps & { readonly unnamed?: string }) {
  const c = row.control;
  const field = useTextField({
    landed,
    reset,
    row,
    write,
    ...(unnamed === undefined ? {} : { unnamed }),
  });
  const { dirty, placeholder, refusal, secret, typed } = field;
  const errorId = useId();
  if (!editable(row)) {
    return (
      <span className="text-muted-foreground text-sm">
        {displayValue(row)} <span className="text-xs">· can't be changed here</span>
      </span>
    );
  }
  const bad = refusal !== null;
  return (
    <form
      className="flex flex-col gap-1"
      onSubmit={(e) => {
        e.preventDefault();
        field.submit();
      }}
    >
      <div className="flex flex-wrap items-center gap-2">
        <Tip text={secret ? undefined : typed}>
          <Input
            {...keyboardOf(row)}
            aria-describedby={describedBy(bad && errorId, rowIds)}
            aria-invalid={bad}
            aria-label={row.label}
            className={
              c.k === "text" && c.mono === true ? "font-mono placeholder:font-sans" : undefined
            }
            disabled={disabled}
            min={c.k === "number" ? c.min : undefined}
            onChange={(e) => field.setTyped(e.target.value)}
            placeholder={placeholder}
            step={c.k === "number" ? 1 : undefined}
            type={inputType(row)}
            value={typed}
          />
        </Tip>
        {dirty ? (
          <>
            <Button disabled={disabled || bad} size="dense" type="submit">
              Save
            </Button>
            <Button
              disabled={disabled}
              onClick={field.revert}
              size="dense"
              type="button"
              variant="ghost"
            >
              Revert
            </Button>
          </>
        ) : null}
      </div>
      {refusal === null ? null : (
        <span className="text-muted-foreground text-xs" id={errorId}>
          {refusal}
        </span>
      )}
    </form>
  );
}

function inputType(row: ControlProps["row"]): string {
  if (row.secret === true) {
    return "password";
  }
  return row.control.k === "number" ? "number" : "text";
}
