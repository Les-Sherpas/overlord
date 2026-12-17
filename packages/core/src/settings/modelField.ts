import type { SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useQuery } from "@tanstack/react-query";
import { useContext, useState } from "react";
import { groupModels, levelOf, modelName } from "../models";
import { type ControlProps, MainModel, useField } from "./control";
import { inheritance, inherits } from "./rows";
import { settingsFieldsText } from "./settingsRows.i18n";

/** What an empty field says applies: the model it falls back to, else its own default, else nothing yet. */
function emptySays(row: SettingRow, inherited: string | null): string {
  if (inherited !== null) {
    return inherited;
  }
  return row.default === undefined || row.default === ""
    ? settingsFieldsText("noModel")
    : settingsFieldsText("default", { label: modelName(row.default) });
}

/**
 * A model id's state: picked from the catalog's models (`GET /api/models`), the row's explicit Off where it has one, or
 * typed in full, a `:level` suffix included. Picking a listed model keeps the current `:level`, as the panel's picker
 * did, and writes it at once, as a switch or a choice does; typing one sets it, and `submit` writes what was typed.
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
    hint = settingsFieldsText("notListedModel");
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
    /** A model picked from the list keeps the current `:level` and is written at once; Off too. Typed text waits. */
    pick: (next: string, fromList: boolean) => {
      const v = fromList && next !== off ? `${next}${levelOf(stored)}` : next;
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
