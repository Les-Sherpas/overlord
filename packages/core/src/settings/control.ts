import type { SessionModel, SettingRow } from "@overlord/api/client/types.gen";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import { createContext, useState } from "react";

/**
 * What a model field names as the model it falls back to: the main session's row's value (empty: the agent's default) and the
 * workspace's words. The page provides it from every row, which a row alone does not hold.
 */
export const MainModel = createContext<{
  readonly main: string;
  readonly modelChoices?: Readonly<Record<string, SessionModel>> | undefined;
  readonly vocab: Vocab;
}>({
  main: "",
  vocab: NO_VOCAB,
});

/** What every control gets: its row, and the writes it sends through the row (and the row's dialog). */
export type ControlProps = {
  readonly row: SettingRow;
  readonly write: (value: string, modelChoice?: SessionModel) => void;
  /** Give the row its default back; null for a row with no default. */
  readonly reset: (() => void) | null;
  readonly disabled: boolean;
  /** How many writes have landed: a field starts again from the stored value on each, without being remounted. */
  readonly landed: number;
  /** The ids of the row's description, warning and refusal, for the control's `aria-describedby`. */
  readonly describedBy?: string | undefined;
  /** The server's refusal of the last write, for a control that covers the row (a dialog) and must say it itself. */
  readonly error?: string | undefined;
};

/** Whether anything writes the row: a verb, a toggle or a value on stdin; else it only reads. */
export function editable(row: SettingRow): boolean {
  return row.set !== undefined || row.toggle !== undefined || row.stdinSet !== undefined;
}

/**
 * A field's typed state, started again from `start` when the stored value (`stored`) changes, say another tab wrote
 * it, or a write lands (a secret field, whose stored value never shows, empties). State is reset during render rather
 * than by a remount, which would drop keyboard focus.
 */
export function useField<T>(
  stored: string,
  landed: number,
  start: T,
): readonly [T, (next: T) => void] {
  const [typed, setTyped] = useState(start);
  const [seen, setSeen] = useState({ landed, stored });
  if (seen.stored !== stored || seen.landed !== landed) {
    setSeen({ landed, stored });
    setTyped(start);
  }
  return [typed, setTyped];
}
