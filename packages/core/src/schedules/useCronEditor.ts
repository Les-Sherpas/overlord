import type { SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useWriteSetting } from "@overlord/api/settings/writes";
import { useContext, useMemo, useState } from "react";
import { Announce } from "../settings/announce";
import { MINUTE_MS } from "../time";
import { checkSchedule, describeSchedule, nextRuns } from "./cron";
import {
  buildExpression,
  EVERY_MINUTE,
  type Field,
  type FieldName,
  type Fields,
  fieldsFor,
  type PresetId,
  parseFields,
  presetOf,
} from "./cronFields";
import { cronEditorText } from "./useCronEditor.i18n";

/** How many fire times the editor previews. */
export const PREVIEW_RUNS = 5;

export type EditorTab = "builder" | "advanced";

/** What {@link useScheduleEditor} hands the editor's views. */
export interface ScheduleEditorState {
  /** Whether the text differs from the stored schedule. */
  readonly changed: boolean;
  /** Why the daemon would refuse the text; null when it takes it. */
  readonly error: string | null;
  /** The builder's view of the text; null for a text it cannot show. */
  readonly fields: Fields | null;
  /** The text is valid but no date matches it. */
  readonly never: boolean;
  /** The builder's preset; null with no `fields`. */
  readonly preset: PresetId | null;
  /** The next {@link PREVIEW_RUNS} fire times, epoch ms. */
  readonly runs: readonly number[];
  readonly save: () => void;
  /** The daemon's refusal of the last save. */
  readonly saveError: string | undefined;
  readonly saving: boolean;
  /** The text in words; null while it is refused. */
  readonly sentence: string | null;
  readonly setField: (name: FieldName, field: Field) => void;
  readonly setFields: (fields: Fields) => void;
  readonly setPreset: (preset: PresetId) => void;
  readonly setTab: (tab: EditorTab) => void;
  readonly setText: (text: string) => void;
  readonly tab: EditorTab;
  readonly text: string;
}

/**
 * The state of one schedule's editor: its text (the one source of truth, so a schedule saved untouched is saved as it
 * was), the builder's view of that text, the text in words, its next fire times and its save. Builder controls rewrite
 * the text; typing in the text moves the builder. `onSaved` runs once the daemon has taken the new schedule.
 */
export function useScheduleEditor({
  row,
  project,
  now,
  onSaved,
}: {
  readonly row: SettingRow;
  readonly project: string;
  readonly now: number;
  readonly onSaved: () => void;
}): ScheduleEditorState {
  const announce = useContext(Announce);
  const stored = row.value ?? "";
  const [text, setText] = useState(stored);
  const [tab, setTab] = useState<EditorTab>(parseFields(stored) === null ? "advanced" : "builder");
  const [pinnedCustom, setPinnedCustom] = useState(false);
  const write = useWriteSetting(project, row.id, {
    onMutate: () => undefined,
    onRefreshed: () => undefined,
    onWritten: () => {
      announce(cronEditorText("saved", { label: row.label }));
      onSaved();
    },
  });
  const fields = useMemo(() => parseFields(text), [text]);
  const error = useMemo(() => checkSchedule(text), [text]);
  const minute = Math.floor(now / MINUTE_MS);
  const runs = useMemo(() => nextRuns(text, minute * MINUTE_MS, PREVIEW_RUNS), [text, minute]);
  let preset: PresetId | null = null;
  if (fields !== null) {
    preset = pinnedCustom ? "custom" : presetOf(fields);
  }
  // An edit drops the refusal of the last save: it was about text that is gone.
  const edit = (next: string) => {
    write.reset();
    setText(next);
  };
  const setFields = (next: Fields) => edit(buildExpression(next));
  return {
    changed: text.trim() !== stored.trim(),
    error,
    fields,
    never: error === null && runs.length === 0,
    preset,
    runs,
    save: () => write.mutate({ unset: false, value: text.trim() }),
    saveError: write.isError ? messageOf(write.error) : undefined,
    saving: write.isPending,
    sentence: error === null ? describeSchedule(text) : null,
    setField: (name: FieldName, field: Field) => {
      if (fields !== null) {
        setFields({ ...fields, [name]: field });
      }
    },
    setFields,
    setPreset: (id: PresetId) => {
      setPinnedCustom(id === "custom");
      if (id !== "custom") {
        setFields(fieldsFor(id, fields ?? EVERY_MINUTE));
      }
    },
    setTab,
    setText: (next: string) => {
      setPinnedCustom(false);
      edit(next);
    },
    tab,
    text,
  };
}
