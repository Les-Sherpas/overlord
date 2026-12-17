import {
  type AskPart,
  bounds,
  type CardControl,
  type ChoiceControl,
  type FieldControl,
  type FormControl,
} from "@overlord/core/asks/parseForm";
import { useFieldIds } from "@overlord/core/fieldIds";
import { cn } from "cn";
import { CheckIcon, XIcon } from "lucide-react";
import { ImageThumb } from "@/components/ImageThumb";
import { Markdown } from "@/components/Markdown";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NATIVE_SELECT } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import { askControlText } from "./AskControl.i18n";

/** One choice row: at least 28px tall at the desk, 44px under a finger, its text wrapping beside the box. */
const CHOICE_ROW =
  "-mx-1 flex min-h-7 items-start gap-2 rounded-md px-1 py-0.5 pointer-coarse:min-h-11 pointer-coarse:items-center";

/** Every label, legend and choice: wrapped anywhere a long word needs, without a lone word on the last line. */
const WRAP = "[overflow-wrap:anywhere] text-pretty";

/** What every control takes: why it is refused (null until the form was tried, or when it passes), and its edits. */
type ControlProps<C> = {
  readonly control: C;
  readonly problem: string | null;
  readonly disabled: boolean;
  /** Every change hands back a new control, never the old one changed. */
  readonly onChange: (next: FormControl) => void;
};

/** A choice's label, its required star seen and its "(required)" heard. */
function Label({ control }: { readonly control: ChoiceControl }) {
  return (
    <>
      {control.label}
      {control.required ? <span aria-hidden="true"> *</span> : null}
      {control.required ? <span className="sr-only">{askControlText("required")}</span> : null}
    </>
  );
}

/** Why a control is refused, under it; as large as the field's text under a finger. */
function Problem({ id, problem }: { readonly id: string; readonly problem: string | null }) {
  return problem === null ? null : (
    <p className="text-destructive text-xs pointer-coarse:text-sm" id={id}>
      {problem}
    </p>
  );
}

/** What a control says under itself before anything is wrong: a preset, a range, a length cap. */
function Hint({ id, children }: { readonly id: string; readonly children: string }) {
  return (
    <p className="text-muted-foreground text-xs tabular-nums" id={id}>
      {children}
    </p>
  );
}

/**
 * A single `<select>`: drawn as one. An empty-valued option is the form's placeholder: shown as the prompt while it
 * (or nothing) is picked, never offered as an answer. The model keeps it checked, so an optional select still sends
 * "" as the agent reads it, and `invalid` refuses it on a required one. A select the form left unmarked stands on its
 * first option (`preset`), which the agent sends as the answer: the select says so until the owner opens or changes it.
 */
function SelectControl({
  control,
  problem,
  disabled,
  onChange,
  session,
}: ControlProps<ChoiceControl> & { readonly session: string }) {
  const picked = control.choices.findIndex((c) => c.checked);
  const prompt = control.choices.find((c) => c.value === "")?.label || askControlText("choose");
  const answered = picked >= 0 && control.choices[picked]?.value !== "";
  const preset = control.preset === true && !disabled;
  const ids = useFieldIds({ error: problem !== null, hint: preset });
  // Opening the picker is reading it: the preset becomes the owner's answer, even when kept.
  const seen = () => {
    if (control.preset === true) {
      onChange({ ...control, preset: false });
    }
  };
  return (
    <div className="flex min-w-0 flex-col gap-1 text-sm">
      <label className={cn("font-medium", WRAP)} htmlFor={ids.id}>
        <Label control={control} />
      </label>
      <select
        aria-describedby={ids.describedBy}
        aria-invalid={problem !== null}
        className={cn(NATIVE_SELECT, answered ? null : "text-muted-foreground")}
        disabled={disabled}
        id={ids.id}
        onChange={(e) => {
          const at = Number(e.target.value);
          onChange({
            ...control,
            choices: control.choices.map((c, i) => ({ ...c, checked: i === at })),
            preset: false,
          });
        }}
        onKeyDown={(e) => {
          if (e.key !== "Tab" && e.key !== "Shift" && !e.metaKey && !e.ctrlKey) {
            seen();
          }
        }}
        onPointerDown={seen}
        value={answered ? String(picked) : ""}
      >
        <option disabled hidden value="">
          {prompt}
        </option>
        {control.choices.map((choice, at) =>
          choice.value === "" ? null : (
            <option
              className="text-foreground"
              disabled={choice.disabled}
              // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its options, and two may share a value.
              key={at}
              value={String(at)}
            >
              {choice.label}
            </option>
          ),
        )}
      </select>
      {preset ? <Hint id={ids.hintId}>{askControlText("preset", { session })}</Hint> : null}
      <Problem id={ids.errorId} problem={problem} />
    </div>
  );
}

/**
 * A group's "Other": its box or radio beside a text field. Typing checks it (and, in a radio group, unchecks the
 * listed options); the words are what it sends.
 */
function OtherChoice({
  control,
  disabled,
  onChange,
}: Omit<ControlProps<ChoiceControl>, "problem">) {
  const other = control.other;
  const ids = useFieldIds({ error: false, hint: false });
  if (other === undefined) {
    return null;
  }
  const type = control.multi ? "checkbox" : "radio";
  const set = (next: { checked: boolean; text: string }) =>
    onChange({
      ...control,
      choices:
        next.checked && !control.multi
          ? control.choices.map((c) => ({ ...c, checked: false }))
          : control.choices,
      other: next,
    });
  return (
    <div className={cn(CHOICE_ROW, disabled ? "text-subtle-foreground" : null)}>
      {/* The box and the room round it are one label: under a finger it is a 44px target, with the box where the
          listed options' own sit. Typing in the field still checks it. */}
      <label className="mt-2 flex shrink-0 pointer-coarse:-my-0.5 pointer-coarse:-ml-3.5 pointer-coarse:mt-0 pointer-coarse:h-11 pointer-coarse:w-11 pointer-coarse:items-center pointer-coarse:justify-center">
        <input
          aria-label={askControlText("other")}
          checked={other.checked}
          className="size-4 accent-primary"
          disabled={disabled}
          id={ids.id}
          name={control.name}
          onChange={(e) => set({ ...other, checked: e.target.checked })}
          type={type}
        />
      </label>
      <Input
        aria-label={askControlText("otherAnswer", { label: control.label })}
        className="h-7 min-w-0 flex-1 pointer-coarse:h-11"
        disabled={disabled}
        onChange={(e) => set({ checked: e.target.value.trim() !== "", text: e.target.value })}
        placeholder={askControlText("otherPlaceholder")}
        value={other.text}
      />
    </div>
  );
}

/**
 * One `<booldeck>` card: its question, its detail as markdown, and Yes / No as a pressed pair; pressing the pressed
 * one again skips the card. ← and → answer No and Yes from anywhere on the card, as a card deck swipes.
 */
function CardView({ control, disabled, onChange }: Omit<ControlProps<CardControl>, "problem">) {
  const set = (value: boolean) =>
    onChange({ ...control, value: control.value === value ? null : value });
  return (
    <fieldset
      className={cn(
        "flex min-w-0 flex-col gap-2 rounded-lg border bg-card p-3 text-sm",
        control.value === true ? "border-ok-border bg-ok-soft" : null,
        control.value === false ? "border-destructive-border bg-destructive-soft" : null,
      )}
      onKeyDown={(e) => {
        if (disabled || e.target instanceof HTMLInputElement) {
          return;
        }
        if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
          e.preventDefault();
          set(e.key === "ArrowRight");
        }
      }}
    >
      <legend className={cn("float-left w-full font-medium", WRAP)}>{control.label}</legend>
      {control.detail === "" ? null : (
        <div className={cn("text-muted-foreground", WRAP)}>
          <Markdown image={ImageThumb} text={control.detail} />
        </div>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          aria-pressed={control.value === false}
          className="max-sm:h-11 max-sm:flex-1"
          disabled={disabled}
          onClick={() => set(false)}
          size="sm"
          type="button"
          // i18n-ignore: button variants
          variant={control.value === false ? "destructive" : "outline"}
        >
          <XIcon aria-hidden="true" />
          {askControlText("no")}
        </Button>
        <Button
          aria-pressed={control.value === true}
          className="max-sm:h-11 max-sm:flex-1"
          disabled={disabled}
          onClick={() => set(true)}
          size="sm"
          type="button"
          // i18n-ignore: button variants
          variant={control.value === true ? "default" : "outline"}
        >
          <CheckIcon aria-hidden="true" />
          {askControlText("yes")}
        </Button>
        <span className="self-center text-xs text-muted-foreground max-sm:hidden">
          {askControlText(control.value === null ? "keys" : "pressAgain")}
        </span>
      </div>
    </fieldset>
  );
}

/** A radio or checkbox group, or a `<select multiple>` drawn as checkboxes; read-only once the ask is settled. */
function ChoiceGroup({ control, problem, disabled, onChange }: ControlProps<ChoiceControl>) {
  const ids = useFieldIds({ error: problem !== null, hint: false });
  const type = control.multi ? "checkbox" : "radio";
  return (
    <fieldset
      aria-describedby={ids.describedBy}
      aria-invalid={problem !== null}
      className="flex min-w-0 flex-col gap-1 text-sm"
      disabled={disabled}
      // A radio group is one answer; a checkbox group stays a plain group. Either says "required" in its legend,
      // since the visible star is hidden from assistive technology.
      // i18n-ignore: an ARIA role
      role={control.multi ? undefined : "radiogroup"}
    >
      <legend className={cn("mb-1 font-medium", WRAP, disabled ? "text-muted-foreground" : null)}>
        <Label control={control} />
      </legend>
      {control.choices.map((choice, at) => (
        <label
          className={cn(
            CHOICE_ROW,
            disabled || choice.disabled ? "text-subtle-foreground" : "hover:bg-muted",
          )}
          // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its choices, and two may share a value.
          key={at}
        >
          <input
            checked={choice.checked}
            className="mt-0.5 size-4 shrink-0 accent-primary pointer-coarse:mt-0"
            disabled={choice.disabled}
            name={control.name}
            onChange={(e) =>
              onChange({
                ...control,
                choices: control.choices.map((c, i) => {
                  if (i === at) {
                    return { ...c, checked: e.target.checked };
                  }
                  return control.multi ? c : { ...c, checked: false };
                }),
                ...(control.other === undefined || control.multi
                  ? {}
                  : { other: { ...control.other, checked: false } }),
              })
            }
            type={type}
          />
          <span className={cn("min-w-0", WRAP)}>{choice.label}</span>
        </label>
      ))}
      <OtherChoice control={control} disabled={disabled} onChange={onChange} />
      <Problem id={ids.errorId} problem={problem} />
    </fieldset>
  );
}

/** What a field allows, said before it is broken: a number's range, or a length cap, counted once it is near. */
function hintOf(control: FieldControl): string | null {
  if (control.kind === "number") {
    return bounds(control);
  }
  const cap = control.maxlength;
  if (cap === null) {
    return null;
  }
  return control.value.length < cap * 0.8
    ? askControlText("upTo", { cap })
    : askControlText("count", { cap, length: control.value.length });
}

/** A typed field. */
function Field({ control, problem, disabled, onChange }: ControlProps<FieldControl>) {
  const hint = hintOf(control);
  const ids = useFieldIds({ error: problem !== null, hint: hint !== null && !disabled });
  const bound = {
    "aria-describedby": ids.describedBy,
    "aria-invalid": problem !== null,
    "aria-required": control.required,
    disabled,
    id: ids.id,
    maxLength: control.maxlength ?? undefined,
  };
  return (
    <div className="flex min-w-0 flex-col gap-1 text-sm">
      <label
        className={cn("font-medium", WRAP, disabled ? "text-muted-foreground" : null)}
        htmlFor={ids.id}
      >
        {control.label}
        {control.required ? <span aria-hidden="true"> *</span> : null}
      </label>
      {control.kind === "textarea" ? (
        <Textarea
          {...bound}
          className="max-h-48"
          onChange={(e) => onChange({ ...control, value: e.target.value })}
          value={control.value}
        />
      ) : (
        <Input
          {...bound}
          max={control.max ?? undefined}
          min={control.min ?? undefined}
          onChange={(e) => onChange({ ...control, value: e.target.value })}
          type={control.kind}
          value={control.value}
        />
      )}
      {hint === null || disabled ? null : <Hint id={ids.hintId}>{hint}</Hint>}
      <Problem id={ids.errorId} problem={problem} />
    </div>
  );
}

/**
 * One part of an ask as the owner reads it: the session's prose as context, a control as the form states it. `lead`
 * marks the paragraph that opens the ask, the one most likely to carry the risk, drawn at full contrast.
 */
export function AskPartView({
  part,
  session,
  lead = false,
  ...props
}: Omit<ControlProps<never>, "control"> & {
  readonly part: AskPart;
  readonly session: string;
  readonly lead?: boolean;
}) {
  switch (part.kind) {
    case "prose":
      if (part.markdown !== undefined) {
        return (
          <div
            className={cn("min-w-0 text-sm", lead ? "text-foreground" : "text-muted-foreground")}
          >
            <Markdown image={ImageThumb} text={part.markdown} />
          </div>
        );
      }
      return part.heading ? (
        <h3 className={cn("font-medium text-foreground", WRAP)}>{part.text}</h3>
      ) : (
        <p className={cn(lead ? "text-foreground" : "text-muted-foreground", WRAP)}>{part.text}</p>
      );
    case "hidden":
      return null;
    case "card":
      return <CardView control={part} disabled={props.disabled} onChange={props.onChange} />;
    case "choice":
      return part.source === "select" && !part.multi ? (
        <SelectControl session={session} control={part} {...props} />
      ) : (
        <ChoiceGroup control={part} {...props} />
      );
    default:
      return <Field control={part} {...props} />;
  }
}
