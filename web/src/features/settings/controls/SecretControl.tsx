/**
 * The Secrets section's writes: a sealed secret set, rotated or deleted, and a new one added from the key row. A value
 * goes into a masked field and straight to `PUT /api/secrets/{scope}/{name}`; nothing here ever shows one.
 */

import type { SettingRow } from "@overlord/api/client/types.gen";
import { loses } from "@overlord/core/settings/rows";
import { SECRET_SCOPES, useAddSecret, useSecretControl } from "@overlord/core/settings/secret";
import { type ReactNode, useId, useState } from "react";
import { Callout } from "@/components/panel/Callout";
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
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";

type Sealed = NonNullable<SettingRow["sealed"]>;

type SecretProps = { readonly row: SettingRow; readonly project: string };

/** The confirm before a stored secret is deleted; says who loses it and why a delete was refused. */
function DeleteDialog({
  named,
  sealed,
  error,
  pending,
  open,
  onOpenChange,
  onDelete,
}: {
  readonly named: string;
  readonly sealed: Sealed;
  readonly error: string | null;
  readonly pending: boolean;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly onDelete: () => void;
}) {
  return (
    <AlertDialog onOpenChange={onOpenChange} open={open}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>Delete {named}</AlertDialogTitle>
          <AlertDialogDescription>{loses(sealed)} Its history stays.</AlertDialogDescription>
        </AlertDialogHeader>
        {error === null ? null : (
          <Callout className="max-w-none" title="Not deleted" tone="fault">
            {error}
          </Callout>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <Button disabled={pending} onClick={onDelete} variant="destructive">
            Delete
          </Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

/** A sealed secret's actions: set (or rotate) its value, and delete it once it is stored. */
export function SecretControl({ row, project }: SecretProps) {
  const secret = useSecretControl(row, project);
  const { named, sealed } = secret;
  if (!sealed) {
    return null;
  }
  return (
    <div className="flex flex-wrap gap-3">
      <Button onClick={secret.openSet} size="sm" variant="outline">
        {sealed.stored ? "Rotate value…" : "Set value…"}
      </Button>
      {sealed.stored ? (
        <Button onClick={secret.openDelete} size="sm" variant="ghost">
          Delete…
        </Button>
      ) : null}
      <ValueDialog
        description={secret.setDescription}
        error={secret.saveError}
        onOpenChange={secret.changeSetOpen}
        open={secret.open === "set"}
        pending={secret.savePending}
        save={secret.saveValue}
        title={`${sealed.stored ? "Rotate" : "Set"} ${named}`}
      />
      <DeleteDialog
        error={secret.deleteError}
        named={named}
        onDelete={secret.deleteSecret}
        onOpenChange={secret.changeDeleteOpen}
        open={secret.open === "delete"}
        pending={secret.deletePending}
        sealed={sealed}
      />
    </div>
  );
}

/** The key row's action: a new secret, its scope and name chosen, its value pasted. */
export function AddSecretControl({ row, project }: SecretProps) {
  const add = useAddSecret(row, project);
  const { name, nameBad, scope } = add;
  const id = useId();
  return (
    <>
      <Button disabled={!row.key} onClick={add.openDialog} size="sm" variant="outline">
        {add.label}
      </Button>
      <ValueDialog
        description={add.description}
        disabled={!add.nameOk}
        error={add.saveError}
        onOpenChange={add.changeOpen}
        open={add.open}
        pending={add.savePending}
        save={add.saveValue}
        title="Add a secret"
      >
        <div className="flex flex-wrap gap-2">
          <div className="flex flex-col gap-1.5">
            <span className="font-medium text-sm" id={`${id}-scope`}>
              Scope
            </span>
            <Select
              items={SECRET_SCOPES}
              onValueChange={(value) => {
                if (value !== null) {
                  add.setScope(value);
                }
              }}
              value={scope}
            >
              <SelectTrigger aria-labelledby={`${id}-scope`}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {SECRET_SCOPES.map((s) => (
                  <SelectItem key={s.value} value={s.value}>
                    {s.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <label className="font-medium text-sm" htmlFor={`${id}-name`}>
              Name
            </label>
            <Input
              autoCapitalize="characters"
              autoComplete="off"
              autoCorrect="off"
              aria-describedby={`${id}-rule`}
              aria-invalid={nameBad}
              className="font-mono"
              id={`${id}-name`}
              onChange={(e) => add.setName(e.target.value)}
              placeholder="NTFY_TOKEN"
              spellCheck={false}
              value={name}
            />
          </div>
          <p className="w-full text-muted-foreground text-xs" id={`${id}-rule`}>
            Capitals, digits and _, starting with a capital.
          </p>
        </div>
      </ValueDialog>
    </>
  );
}

/**
 * A masked field in a dialog: Save sends it, the field empties after every try (paste it again on a refusal) and on
 * every close, so an abandoned value is never kept for the next open.
 */
function ValueDialog({
  title,
  description,
  open,
  onOpenChange,
  save,
  pending,
  error,
  disabled = false,
  children,
}: {
  readonly title: string;
  readonly description: string;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly save: (value: string) => void;
  readonly pending: boolean;
  readonly error: string | null;
  readonly disabled?: boolean;
  readonly children?: ReactNode;
}) {
  const [value, setValue] = useState("");
  const id = useId();
  return (
    <Dialog
      onOpenChange={(next) => {
        if (!next) {
          setValue("");
        }
        onOpenChange(next);
      }}
      open={open}
    >
      <DialogContent>
        <form
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            save(value);
            setValue("");
          }}
        >
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>{description}</DialogDescription>
          </DialogHeader>
          {children}
          <div className="flex flex-col gap-1.5">
            <label className="font-medium text-sm" htmlFor={id}>
              Value
            </label>
            <Input
              autoComplete="off"
              id={id}
              onChange={(e) => setValue(e.target.value)}
              placeholder="Paste the value"
              type="password"
              value={value}
            />
          </div>
          {error === null ? null : (
            <Callout className="max-w-none" title="Not saved" tone="fault">
              {error} · Paste the value again to retry.
            </Callout>
          )}
          <DialogFooter>
            <DialogClose render={<Button type="button" variant="outline" />}>Cancel</DialogClose>
            <Button disabled={disabled || pending || value === ""} type="submit">
              Save
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
