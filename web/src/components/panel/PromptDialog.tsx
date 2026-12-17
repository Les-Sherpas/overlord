import type { Act } from "@overlord/core/panel/actions";
import type { Prompt } from "@overlord/core/panel/context";
import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { kitText } from "../kit.i18n";

/**
 * The open prompt: its fields, each required and marked so, then its button, which runs the action and closes the
 * dialog. The button stays enabled: pressed with a field empty, it says which one and moves focus to it.
 */
export function PromptDialog({
  prompt,
  onClose,
  act,
}: {
  readonly prompt: Prompt;
  readonly onClose: () => void;
  readonly act: (a: Act) => void;
}) {
  const [values, setValues] = useState<Readonly<Record<string, string>>>({});
  const [tried, setTried] = useState(false);
  const id = useId();
  const empty = prompt.fields.filter((f) => (values[f.name] ?? "").trim() === "");
  return (
    <Dialog onOpenChange={(open) => (open ? undefined : onClose())} open>
      <DialogContent>
        <form
          className="flex flex-col gap-3"
          noValidate
          onSubmit={(event) => {
            event.preventDefault();
            const first = empty[0];
            if (first === undefined) {
              act(prompt.act(values));
              onClose();
              return;
            }
            setTried(true);
            document.getElementById(`${id}-${first.name}`)?.focus();
          }}
        >
          <DialogHeader>
            <DialogTitle>{prompt.title}</DialogTitle>
            {prompt.description === undefined ? null : (
              <DialogDescription>{prompt.description}</DialogDescription>
            )}
          </DialogHeader>
          {prompt.fields.map((field) => {
            const fieldId = `${id}-${field.name}`;
            const errorId = `${fieldId}-error`;
            const invalid = tried && empty.includes(field);
            const props = {
              "aria-describedby": invalid ? errorId : undefined,
              "aria-invalid": invalid || undefined,
              id: fieldId,
              required: true,
              value: values[field.name] ?? "",
            };
            return (
              <div className="flex flex-col gap-1 text-sm" key={field.name}>
                <label htmlFor={fieldId}>
                  {field.label} <span className="text-muted-foreground">{kitText("required")}</span>
                </label>
                {field.multiline ? (
                  <Textarea
                    {...props}
                    onChange={(e) => setValues({ ...values, [field.name]: e.target.value })}
                  />
                ) : (
                  <Input
                    {...props}
                    onChange={(e) => setValues({ ...values, [field.name]: e.target.value })}
                  />
                )}
                {invalid ? (
                  <p className="text-xs text-destructive" id={errorId}>
                    {kitText("cantBeEmpty", { label: field.label })}
                  </p>
                ) : null}
              </div>
            );
          })}
          <DialogFooter>
            <Button onClick={onClose} type="button" variant="outline">
              {kitText("cancel")}
            </Button>
            <Button type="submit">{prompt.confirm}</Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
