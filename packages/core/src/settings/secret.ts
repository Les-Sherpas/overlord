import type { SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useSettingsKeyState } from "@overlord/api/settings/query";
import { useSecretWrites } from "@overlord/api/settings/secrets";
import { useState } from "react";
import { landing, scopeName } from "./rows";

export type SecretScope = "perso" | "work";

/** What a secret's name may be: what a `${VAR}` and an env var accept. */
const SECRET_NAME = /^[A-Z][A-Z0-9_]{0,63}$/u;

/** Said in a value's dialog while the key cannot open secrets: the value is kept, but nothing reads it yet. */
const KEY_BLOCKED =
  "The key is missing or wrong, so nothing can read this value until the key is fixed.";

export const SECRET_SCOPES: readonly { readonly value: SecretScope; readonly label: string }[] = [
  { label: scopeName("perso"), value: "perso" },
  { label: scopeName("work"), value: "work" },
];

/** `said`, with the key's trouble after it while the key cannot open secrets. */
function keyBlockedNote(said: string, keyState: string | undefined): string {
  return keyState === undefined || keyState === "ok" ? said : `${said} ${KEY_BLOCKED}`;
}

/** A sealed secret's actions: set (or rotate) its value, and delete it once it is stored. `target` is null on a row with no secret. */
export function useSecretControl(row: SettingRow, project: string) {
  const sealed = row.sealed;
  const { put, remove } = useSecretWrites(project);
  const [open, setOpen] = useState<"set" | "delete" | null>(null);
  const keyState = useSettingsKeyState(project);
  const path = sealed === undefined ? null : { name: row.label, scope: sealed.scope };
  const named =
    sealed === undefined ? "" : `${row.label} (${scopeName(sealed.scope).toLowerCase()})`;
  return {
    changeDeleteOpen: (next: boolean) => {
      if (!next) {
        remove.reset();
      }
      setOpen(next ? "delete" : null);
    },
    changeSetOpen: (next: boolean) => {
      if (!next) {
        put.reset();
      }
      setOpen(next ? "set" : null);
    },
    deleteError: remove.isError ? messageOf(remove.error) : null,
    deletePending: remove.isPending,
    deleteSecret: () => {
      if (path !== null) {
        remove.mutate({ path }, { onSuccess: () => setOpen(null) });
      }
    },
    named,
    open,
    openDelete: () => setOpen("delete"),
    openSet: () => setOpen("set"),
    saveError: put.isError ? messageOf(put.error) : null,
    savePending: put.isPending,
    saveValue: (value: string) => {
      if (path !== null) {
        put.mutate({ body: { value }, path }, { onSuccess: () => setOpen(null) });
      }
    },
    sealed,
    setDescription: sealed === undefined ? "" : keyBlockedNote(landing(sealed), keyState),
  };
}

/** The key row's action: a new secret, its scope and name chosen, its value pasted. */
export function useAddSecret(row: SettingRow, project: string) {
  const { put } = useSecretWrites(project);
  const [open, setOpen] = useState(false);
  const [scope, setScope] = useState<SecretScope>("perso");
  const [name, setName] = useState("");
  const nameOk = SECRET_NAME.test(name);
  const sealedTo = "The value is sealed to the key and stored; nothing shows it again.";
  return {
    changeOpen: (next: boolean) => {
      if (!next) {
        put.reset();
      }
      setOpen(next);
    },
    description: row.key?.state === "ok" ? sealedTo : `${sealedTo} ${KEY_BLOCKED}`,
    label: row.control.k === "action" ? row.control.label : "Add a secret…",
    name,
    nameBad: name !== "" && !nameOk,
    nameOk,
    open,
    openDialog: () => setOpen(true),
    saveError: put.isError ? messageOf(put.error) : null,
    savePending: put.isPending,
    saveValue: (value: string) =>
      put.mutate(
        { body: { value }, path: { name, scope } },
        {
          onSuccess: () => {
            setOpen(false);
            setName("");
          },
        },
      ),
    scope,
    setName,
    setScope,
  };
}
