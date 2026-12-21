import { messageOf } from "@overlord/api/errors";
import {
  type Lens,
  type LensControl,
  type LensValues,
  useActOnLens,
} from "@overlord/api/lenses/query";
import { cn } from "cn";
import { useId, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Checkbox } from "@/components/atoms/Checkbox";
import { Label } from "@/components/atoms/Label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";

type Input = Exclude<LensControl, { kind: "button" }>;

/** What each input holds before the user touches it: the control's own starting value, else its first option or its minimum. */
export function startingValues(
  controls: readonly LensControl[],
): Record<string, string | number | boolean> {
  const values: Record<string, string | number | boolean> = {};
  for (const control of controls) {
    if (control.kind === "radio" || control.kind === "select") {
      values[control.id] = control.value ?? control.options[0]?.id ?? "";
    } else if (control.kind === "checkbox") {
      values[control.id] = control.checked ?? false;
    } else if (control.kind === "slider") {
      values[control.id] = control.value ?? control.min;
    }
  }
  return values;
}

function RadioControl({
  control,
  value,
  disabled,
  onChange,
}: {
  readonly control: Extract<Input, { kind: "radio" }>;
  readonly value: string;
  readonly disabled: boolean;
  readonly onChange: (next: string) => void;
}) {
  const name = useId();
  return (
    <fieldset className="flex min-w-0 flex-col gap-1 border-0 p-0">
      <legend className="mb-1 font-medium text-muted-foreground text-xs">{control.label}</legend>
      {control.options.map((option) => (
        <label
          className="-mx-1 flex min-h-7 items-center gap-2 rounded-md px-1 hover:bg-muted pointer-coarse:min-h-11"
          key={option.id}
        >
          <input
            checked={value === option.id}
            className="size-4 shrink-0 accent-primary"
            disabled={disabled}
            name={name}
            onChange={() => onChange(option.id)}
            type="radio"
            value={option.id}
          />
          <span>{option.label}</span>
        </label>
      ))}
    </fieldset>
  );
}

function SelectControl({
  control,
  value,
  disabled,
  onChange,
}: {
  readonly control: Extract<Input, { kind: "select" }>;
  readonly value: string;
  readonly disabled: boolean;
  readonly onChange: (next: string) => void;
}) {
  const id = useId();
  const items = control.options.map((o) => ({ label: o.label, value: o.id }));
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <Label htmlFor={id}>{control.label}</Label>
      <Select
        disabled={disabled}
        items={items}
        onValueChange={(next) => {
          if (typeof next === "string") {
            onChange(next);
          }
        }}
        value={value}
      >
        <SelectTrigger className="w-auto min-w-40 max-w-full" id={id}>
          <SelectValue className="min-w-0 truncate" />
        </SelectTrigger>
        <SelectContent className="w-auto min-w-(--anchor-width)">
          {items.map((item) => (
            <SelectItem key={item.value} value={item.value}>
              {item.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

function CheckboxControl({
  control,
  value,
  disabled,
  onChange,
}: {
  readonly control: Extract<Input, { kind: "checkbox" }>;
  readonly value: boolean;
  readonly disabled: boolean;
  readonly onChange: (next: boolean) => void;
}) {
  return (
    <Label className="min-h-7 gap-2 text-sm text-foreground pointer-coarse:min-h-11">
      <Checkbox
        checked={value}
        disabled={disabled}
        onCheckedChange={(next) => onChange(next === true)}
      />
      {control.label}
    </Label>
  );
}

function SliderControl({
  control,
  value,
  disabled,
  onChange,
}: {
  readonly control: Extract<Input, { kind: "slider" }>;
  readonly value: number;
  readonly disabled: boolean;
  readonly onChange: (next: number) => void;
}) {
  const id = useId();
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <Label className="justify-between" htmlFor={id}>
        <span>{control.label}</span>
        <output className="text-foreground tabular-nums" htmlFor={id}>
          {value}
        </output>
      </Label>
      <input
        className="w-full max-w-sm accent-primary pointer-coarse:h-11"
        disabled={disabled}
        id={id}
        max={control.max}
        min={control.min}
        onChange={(event) => onChange(event.currentTarget.valueAsNumber)}
        step={control.step}
        type="range"
        value={value}
      />
    </div>
  );
}

type Value = string | number | boolean;

/** The control for one input, by its kind. */
function InputControl({
  control,
  value,
  disabled,
  onChange,
}: {
  readonly control: Input;
  readonly value: Value;
  readonly disabled: boolean;
  readonly onChange: (next: Value) => void;
}) {
  if (control.kind === "radio") {
    return (
      <RadioControl
        control={control}
        disabled={disabled}
        onChange={onChange}
        value={String(value)}
      />
    );
  }
  if (control.kind === "select") {
    return (
      <SelectControl
        control={control}
        disabled={disabled}
        onChange={onChange}
        value={String(value)}
      />
    );
  }
  if (control.kind === "checkbox") {
    return (
      <CheckboxControl
        control={control}
        disabled={disabled}
        onChange={onChange}
        value={value === true}
      />
    );
  }
  return (
    <SliderControl
      control={control}
      disabled={disabled}
      onChange={onChange}
      value={typeof value === "number" ? value : control.min}
    />
  );
}

/**
 * A lens's controls, drawn by the host under its frame on the chat and the Dashboard alike: its inputs (radio groups,
 * selects, checkboxes, sliders) and its buttons. A press sends every input's value with the button
 * (`POST /api/lenses/{id}/act`) and the lens's session redraws the lens; the controls stay live, since a visual is
 * adjusted again and again, and a line says what was last sent.
 */
export function LensActions({ lens, project }: { readonly lens: Lens; readonly project: string }) {
  const [values, setValues] = useState<LensValues>(() => startingValues(lens.actions));
  const act = useActOnLens(project);
  const [sent, setSent] = useState<string | null>(null);
  const set = (id: string, next: string | number | boolean) =>
    setValues((was) => ({ ...was, [id]: next }));
  const inputs = lens.actions.filter((c): c is Input => c.kind !== "button");
  const buttons = lens.actions.filter(
    (c): c is Extract<LensControl, { kind: "button" }> => c.kind === "button",
  );
  const press = (button: (typeof buttons)[number]) =>
    act.mutate(
      { action: button.id, id: lens.id, values },
      { onSuccess: () => setSent(button.label) },
    );
  return (
    <div className="flex min-w-0 flex-col gap-2" data-lens-actions={lens.id}>
      {inputs.length === 0 ? null : (
        <div className="flex flex-wrap items-start gap-x-6 gap-y-3">
          {inputs.map((control) => (
            <InputControl
              control={control}
              disabled={act.isPending}
              key={control.id}
              onChange={(next) => set(control.id, next)}
              value={values[control.id] ?? ""}
            />
          ))}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-1.5">
        {buttons.map((button) => (
          <Button
            disabled={act.isPending}
            key={button.id}
            onClick={() => press(button)}
            size="dense"
            variant={
              button.danger === true
                ? "destructive"
                : button.default === true
                  ? "default"
                  : "outline"
            }
          >
            {button.label}
          </Button>
        ))}
      </div>
      {act.error === null ? (
        sent === null ? null : (
          <p className={cn("text-(length:--chat-meta) text-muted-foreground")}>Sent: {sent}</p>
        )
      ) : (
        <p className="text-(length:--chat-meta) text-destructive" role="alert">
          {`Your press didn't land: ${messageOf(act.error)}`}
        </p>
      )}
    </div>
  );
}
