import type { SettingRow } from "@overlord/api/client/types.gen";
import { useEffect, useState } from "react";
import { type ControlProps, editable, useField } from "./control";

export type Prompt = NonNullable<SettingRow["prompt"]>;

/**
 * The required placeholders `text` no longer reads in any tag. The server's check is the parse; this one only stops a
 * Save it would refuse, and names what is missing while the text is typed.
 */
export function missingPlaceholders(prompt: Prompt, text: string): string[] {
  if (prompt.kind !== "template") {
    return [];
  }
  // The text of every `{{ … }}` and `{% … %}` tag: where a template reads its values.
  const tags = [...text.matchAll(/\{\{(.*?)\}\}|\{%(.*?)%\}/gsu)]
    .map((m) => m[1] ?? m[2] ?? "")
    .join(" ");
  return prompt.required.filter((name) => !new RegExp(`\\b${name}\\b`, "u").test(tags));
}

/**
 * A default system prompt's editor: the dialog's open state and tab, the text typed (`typed`, started again from the
 * stored text when it changes or a write lands) and what stops its Save (`empty`, `missing`). A landed write closes the
 * dialog as Cancel does; Revert to default drops the override after a second click (`confirming`), as the text it
 * drops can be long. `prompt` is undefined on a row that is no prompt.
 */
export function usePromptEditor({
  row,
  landed,
  reset,
}: Pick<ControlProps, "row" | "landed" | "reset">) {
  const stored = row.value ?? "";
  const prompt = row.prompt;
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<string>("running");
  const [confirming, setConfirming] = useState(false);
  const [typed, setTyped] = useField(stored, landed, stored);
  // A landed write closes the dialog as Cancel does; `useField` already takes the stored text.
  useEffect(() => {
    if (landed > 0) {
      setOpen(false);
      setConfirming(false);
      setTab("running");
    }
  }, [landed]);
  const close = () => {
    setOpen(false);
    setTyped(stored);
    setConfirming(false);
    setTab("running");
  };
  return {
    close,
    confirming,
    dirty: typed !== stored,
    empty: typed.trim() === "",
    lines: stored === "" ? 0 : stored.split("\n").length,
    missing: prompt === undefined ? [] : missingPlaceholders(prompt, typed),
    open,
    // The first click arms the revert, the second drops the override.
    pressRevert: () => {
      if (confirming) {
        reset?.();
      } else {
        setConfirming(true);
      }
    },
    prompt,
    setOpen,
    setTab,
    setTyped,
    shipped: row.default ?? "",
    startFromDefault: () => {
      setTyped(row.default ?? "");
      setTab("running");
    },
    tab,
    typed,
    writable: editable(row),
  };
}
