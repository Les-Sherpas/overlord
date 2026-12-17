import type { SettingRow } from "@overlord/api/client/types.gen";
import { type ControlProps, useField } from "./control";
import { defaultLabel } from "./rows";
import { settingsFieldsText } from "./settingsRows.i18n";

/** Why a typed value is refused before any write: a number that is not whole or is under its minimum; else null. */
export function numberRefusal(control: SettingRow["control"], value: string): string | null {
  if (control.k !== "number" || value === "") {
    return null;
  }
  const n = Number(value);
  return Number.isInteger(n) && n >= control.min
    ? null
    : settingsFieldsText("wholeNumber", { min: control.min });
}

/** A row whose value is an address: its id ends in `url` or `endpoint` (Mimic's, Vigie's, the telemetry endpoint). */
const ADDRESS = /(?:^|[.-])(?:url|endpoint)$/u;

/**
 * How a phone's keyboard should treat a field: a mono value (an address, a path, a command, a key) is typed as it is,
 * never capitalised, corrected or spell-checked, and an address gets the keyboard with `/` and `.com`.
 */
export function keyboardOf(row: SettingRow): {
  readonly autoCapitalize?: "off";
  readonly autoCorrect?: "off";
  readonly spellCheck?: false;
  readonly inputMode?: "url";
} {
  if (row.control.k !== "text" || row.control.mono !== true) {
    return {};
  }
  return {
    autoCapitalize: "off",
    autoCorrect: "off",
    spellCheck: false,
    ...(ADDRESS.test(row.id) ? { inputMode: "url" } : {}),
  };
}

/** What an empty field says: a secret's reason, else the default it gives back, else what the empty value is shown as. */
function placeholderOf(row: SettingRow, unnamed: string | undefined): string | undefined {
  if (row.secret === true) {
    return settingsFieldsText("hiddenReplace");
  }
  if (row.default !== undefined && row.default !== "") {
    return settingsFieldsText("default", { label: defaultLabel(row) });
  }
  return unnamed === undefined ? undefined : settingsFieldsText("shownAs", { value: unnamed });
}

/**
 * A free value's state: the text typed, started again from the stored value when it changes (a secret's field empties
 * once its write lands). `submit` writes a changed, valid value; an emptied field gives the default back where the row
 * has one; an unchanged one writes nothing. `unnamed`: what an empty field is shown as elsewhere, said as its placeholder.
 */
export function useTextField({
  row,
  write,
  reset,
  landed,
  unnamed,
}: Pick<ControlProps, "row" | "write" | "reset" | "landed"> & { readonly unnamed?: string }) {
  const secret = row.secret === true;
  const stored = secret ? "" : (row.draft ?? row.value ?? "");
  const [typed, setTyped] = useField(stored, secret ? landed : 0, stored);
  const value = typed.trim();
  const dirty = value !== stored.trim();
  const refusal = numberRefusal(row.control, value);
  return {
    dirty,
    placeholder: placeholderOf(row, unnamed),
    refusal,
    revert: () => setTyped(stored),
    secret,
    setTyped,
    submit: () => {
      if (!dirty || refusal !== null) {
        return;
      }
      if (value === "" && reset !== null) {
        reset();
      } else if (value !== "") {
        write(value);
      }
    },
    typed,
  };
}
