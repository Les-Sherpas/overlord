/**
 * The Secrets section's writes: a sealed secret set, rotated or deleted, and a new one added from the key row. A value
 * goes into a masked field and straight to `PUT /api/secrets/{scope}/{name}`; nothing here ever shows one.
 */

import type { SettingRow } from "@overlord/api/client/types.gen";
import { loses } from "@overlord/core/settings/rows";
import { secretScopes, useAddSecret, useSecretControl } from "@overlord/core/settings/secret";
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
import { controlsText } from "./controls.i18n";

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
          <AlertDialogTitle>{controlsText("deleteNamed", { name: named })}</AlertDialogTitle>
          <AlertDialogDescription>
            {controlsText("historyStays", { loses: loses(sealed) })}
          </AlertDialogDescription>
        </AlertDialogHeader>
        {error === null ? null : (
          <Callout className="max-w-none" title={controlsText("notDeleted")} tone="fault">
            {error}
          </Callout>
        )}
        <AlertDialogFooter>
          <AlertDialogCancel>{controlsText("cancel")}</AlertDialogCancel>
          <Button disabled={pending} onClick={onDelete} variant="destructive">
            {controlsText("delete")}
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
        {controlsText(sealed.stored ? "rotateValue" : "setValue")}
      </Button>
      {sealed.stored ? (
        <Button onClick={secret.openDelete} size="sm" variant="ghost">
          {controlsText("deleteEllipsis")}
        </Button>
      ) : null}
      <ValueDialog
        description={secret.setDescription}
        error={secret.saveError}
        onOpenChange={secret.changeSetOpen}
        open={secret.open === "set"}
        pending={secret.savePending}
        save={secret.saveValue}
        title={controlsText(sealed.stored ? "rotateNamed" : "setNamed", { name: named })}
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
  const scopeId = `${id}-scope`;
  const nameId = `${id}-name`;
  const ruleId = `${id}-rule`;
  const scopes = secretScopes();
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
        title={controlsText("addSecret")}
      >
        <div className="flex flex-wrap gap-2">
          <div className="flex flex-col gap-1.5">
            <span className="font-medium text-sm" id={scopeId}>
              {controlsText("scope")}
            </span>
            <Select
              items={scopes}
              onValueChange={(value) => {
                if (value !== null) {
                  add.setScope(value);
                }
              }}
              value={scope}
            >
              <SelectTrigger aria-labelledby={scopeId}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {scopes.map((s) => (
                  <SelectItem key={s.value} value={s.value}>
                    {s.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <label className="font-medium text-sm" htmlFor={nameId}>
              {controlsText("name")}
            </label>
            <Input
              autoCapitalize="characters"
              autoComplete="off"
              autoCorrect="off"
              aria-describedby={ruleId}
              aria-invalid={nameBad}
              className="font-mono"
              id={nameId}
              onChange={(e) => add.setName(e.target.value)}
              // i18n-ignore: an environment variable name, the same in every language
              placeholder="NTFY_TOKEN"
              spellCheck={false}
              value={name}
            />
          </div>
          <p className="w-full text-muted-foreground text-xs" id={ruleId}>
            {controlsText("nameRule")}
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
              {controlsText("value")}
            </label>
            <Input
              autoComplete="off"
              id={id}
              onChange={(e) => setValue(e.target.value)}
              placeholder={controlsText("pasteValue")}
              type="password"
              value={value}
            />
          </div>
          {error === null ? null : (
            <Callout className="max-w-none" title={controlsText("notSaved")} tone="fault">
              {controlsText("pasteAgain", { error })}
            </Callout>
          )}
          <DialogFooter>
            <DialogClose render={<Button type="button" variant="outline" />}>
              {controlsText("cancel")}
            </DialogClose>
            <Button disabled={disabled || pending || value === ""} type="submit">
              {controlsText("save")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
