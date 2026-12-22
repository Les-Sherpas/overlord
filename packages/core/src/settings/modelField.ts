import type { Models, SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useQuery } from "@tanstack/react-query";
import { useContext, useState } from "react";
import { groupModels, levelOf, modelName } from "../models";
import { type ControlProps, MainModel, useField } from "./control";
import { inheritance, inherits } from "./rows";

/** What an empty field says applies: the model it falls back to, else its own default, else nothing yet. */
function emptySays(row: SettingRow, inherited: string | null): string {
  if (inherited !== null) {
    return inherited;
  }
  return row.default === undefined || row.default === ""
    ? "No model"
    : `Default: ${modelName(row.default)}`;
}

/** Retain a watcher effort only when both IDs advertise it and the resulting ID is not a different literal model. */
function watcherPick(stored: string, next: string, catalog: Models | undefined): string {
  const suffix = levelOf(stored);
  if (suffix === "" || catalog === undefined || catalog.models.includes(stored)) {
    return next;
  }
  const base = stored.slice(0, -suffix.length);
  const effort = suffix.slice(1);
  const candidate = `${next}${suffix}`;
  return catalog.thinking?.[base]?.includes(effort) &&
    catalog.thinking[next]?.includes(effort) &&
    !catalog.models.includes(candidate)
    ? candidate
    : next;
}

/**
 * A model id's state: picked from the catalog's models (`GET /api/models`), the row's explicit Off where it has one, or
 * typed in full, a `:level` suffix included. A listed pick is written at once, as a switch or a choice is. It retains
 * the current `:level`, except for watchers when the catalog does not support carrying it. `submit` writes typed text.
 * `revert` puts back the stored id; an emptied field shows the model it falls back to. A typed id the list does not
 * hold is said before Save (`hint`), since the row's session restarts on it. `picked`: the field holds the last pick,
 * already sent, so the view offers Save for it only once that write is refused.
 */
export function useModelField({
  row,
  write,
  reset,
}: Pick<ControlProps, "row" | "write" | "reset">) {
  const off = row.control.k === "model" ? row.control.off : undefined;
  const models = useQuery(modelsQuery);
  const { main, vocab } = useContext(MainModel);
  const inherited = inheritance(row, main, vocab);
  // A row on the model it falls back to shows an empty field naming that model, not the model as if picked.
  const stored = inherited !== null && inherits(row) ? "" : (row.value ?? "");
  const [typed, setTyped] = useField(stored, 0, stored);
  const [sent, setSent] = useState<string | null>(null);
  const value = typed.trim();
  const dirty = value !== stored;
  const listed = models.data?.models ?? null;
  // A row whose answer needs a forced tool call: the models whose provider cannot force one are offered, marked as
  // validated after the call, never hidden.
  const enforced = row.control.k === "model" && row.control.enforce === "tool";
  const unforced = new Set(enforced ? (models.data?.no_tool_choice ?? []) : []);
  const base = value.slice(0, value.length - levelOf(value).length);
  const unlisted =
    dirty &&
    value !== "" &&
    value !== off &&
    listed !== null &&
    !listed.includes(base) &&
    !listed.includes(value);
  let hint: string | null = null;
  if (models.isError) {
    hint = messageOf(models.error);
  } else if (unlisted) {
    hint = "Not a listed model: check the spelling before saving.";
  }
  return {
    dirty,
    hint,
    items: groupModels(listed ?? [], { off }),
    loading: models.isPending,
    /** The field's model as a person reads it, its id left in the field: none while empty or set to Off. */
    named: value === "" || value === off ? null : modelName(value),
    off,
    placeholder: emptySays(row, inherited),
    /** A model picked from the list is written at once; Off too. Typed text waits. */
    pick: (next: string, fromList: boolean) => {
      let v = next;
      if (fromList && next !== off) {
        v =
          row.id === "watchers.model"
            ? watcherPick(stored, next, models.data)
            : `${next}${levelOf(stored)}`;
      }
      setTyped(v);
      if (!fromList) {
        setSent(null);
        return;
      }
      const id = v.trim();
      setSent(id);
      if (id !== stored && id !== "") {
        write(id);
      }
    },
    picked: sent !== null && sent === value,
    revert: () => setTyped(stored),
    stored,
    submit: () => {
      if (!dirty) {
        return;
      }
      if (value === "" && reset !== null) {
        reset();
      } else if (value !== "") {
        write(value);
      }
    },
    typed,
    unforced,
  };
}
