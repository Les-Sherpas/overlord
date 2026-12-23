import { describedBy } from "@overlord/core/fieldIds";
import type { ControlProps } from "@overlord/core/settings/control";
import { useModelField } from "@overlord/core/settings/modelField";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { ModelPicker } from "@/components/organisms/ModelPicker";

export function ModelControl(props: ControlProps) {
  const field = useModelField(props);
  const hintId = useId();
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <ModelPicker
        attrs={{
          "aria-describedby": describedBy(field.hint !== null && hintId, props.describedBy),
          "aria-invalid": props.error === undefined ? undefined : true,
          "aria-label": props.row.label,
        }}
        catalogModels={field.catalogModels}
        disabled={props.disabled}
        efforts={field.efforts}
        explicitEffort={field.effort}
        {...(field.fallback === undefined ? {} : { fallback: field.fallback })}
        listed={field.listed}
        off={field.off}
        onPickPair={field.pick}
        pending={field.loading}
        storesSelector={field.storesSelector}
        unforced={field.unforced}
        value={field.model}
      />
      {field.hint === null ? null : (
        <p className="text-sm text-muted-foreground" id={hintId}>
          {field.hint}
        </p>
      )}
      {field.rejected ? (
        <div className="flex flex-wrap gap-1">
          {field.retry === undefined ? null : (
            <Button disabled={props.disabled} onClick={field.retry} size="dense">
              Save
            </Button>
          )}
          <Button disabled={props.disabled} onClick={field.revert} size="dense" variant="ghost">
            Revert
          </Button>
          {field.retry === undefined ? null : (
            <p className="basis-full text-sm text-muted-foreground">
              Save tries again; Revert goes back.
            </p>
          )}
        </div>
      ) : null}
    </div>
  );
}
