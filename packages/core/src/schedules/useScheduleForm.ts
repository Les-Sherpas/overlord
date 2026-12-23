import type { Models, UserSchedule } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useCronExplain, useScheduleSave } from "@overlord/api/schedules";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState, useSyncExternalStore } from "react";
import { isModelPairAvailable, type PendingSelection } from "../models";
import { checkSchedule } from "./cron";
import {
  draftOf,
  inputOf,
  type Preview,
  previewFresh,
  type ScheduleDraft,
  saveBlocker,
  whenKey,
} from "./form";

/** How long the When text rests before a crontab expression in it is explained on its own, ms. */
export const AUTO_EXPLAIN_MS = 400;

/** What {@link useScheduleForm} hands the form. */
export type ScheduleFormState = {
  readonly draft: ScheduleDraft;
  readonly set: (change: Partial<ScheduleDraft>) => void;
  /** overlordd's last reading of the When text; null before the first. */
  readonly preview: Preview | null;
  /** The preview reads another text than the When field holds now. */
  readonly stale: boolean;
  /** A reading is in flight. */
  readonly explaining: boolean;
  /** overlordd's refusal of the When text as it stands; null otherwise. */
  readonly explainError: string | null;
  /** Reads the When text now (the Explain button, Enter in the field). */
  readonly explain: () => void;
  /** Why Save is off; null when it is on. */
  readonly blocker: string | null;
  /** A changed model choice that cannot be saved from the current catalog. */
  readonly modelError: string | null;
  /** A model the user has not yet confirmed with an available effort or no override. */
  readonly pendingSelection: PendingSelection | null;
  readonly setPendingSelection: (pending: PendingSelection | null) => void;
  readonly save: () => void;
  readonly saving: boolean;
  /** overlordd's refusal of the last save; null otherwise. */
  readonly saveError: string | null;
};

type EditorState = {
  readonly draft: ScheduleDraft;
  readonly draftVersion: number;
  readonly enabledTouched: boolean;
  readonly pendingSelection: PendingSelection | null;
  readonly preview: Preview | null;
  readonly reading: { readonly text: string } | null;
  readonly refusal: { readonly text: string; readonly error: string } | null;
  readonly schedule: UserSchedule | null;
  readonly saving: boolean;
  readonly saveError: string | null;
};

/** One form's state, held by its open item when moving the view would otherwise unmount it. */
export type ScheduleEditor = {
  readonly acknowledge: (saved: UserSchedule, order: number) => void;
  /** Follow the enabled value until the form's switch has been explicitly set. */
  readonly rebaseEnabled: (enabled: boolean) => void;
  readonly read: () => EditorState;
  readonly update: (change: Partial<EditorState>) => void;
  readonly subscribe: (listener: () => void) => () => void;
};

export function createScheduleEditor(
  schedule: UserSchedule | null,
  onAcknowledged?: (
    saved: UserSchedule,
    editor: ScheduleEditor,
    created: boolean,
    order: number,
  ) => void,
): ScheduleEditor {
  let state: EditorState = {
    draft: draftOf(schedule),
    draftVersion: 0,
    enabledTouched: false,
    pendingSelection: null,
    preview: null,
    reading: null,
    refusal: null,
    saveError: null,
    saving: false,
    schedule,
  };
  const listeners = new Set<() => void>();
  const editor: ScheduleEditor = {
    acknowledge: (saved, order) => {
      const created = state.schedule === null;
      editor.update({ schedule: saved });
      onAcknowledged?.(saved, editor, created, order);
    },
    read: () => state,
    rebaseEnabled: (enabled) => {
      if (!state.enabledTouched && state.draft.enabled !== enabled) {
        editor.update({ draft: { ...state.draft, enabled } });
      }
    },
    subscribe: (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    update: (change) => {
      state = { ...state, ...change };
      for (const listener of listeners) {
        listener();
      }
    },
  };
  return editor;
}

/** Only the newest reading updates the preview, including if its view unmounts while waiting. */
function useScheduleReading(project: string, editor: ScheduleEditor, key: string) {
  const { mutateAsync: explain } = useCronExplain(project);
  const read = useCallback(
    (text: string) => {
      if (text === "" || editor.read().reading?.text === text) {
        return;
      }
      const request = { text };
      editor.update({ reading: request });
      void explain(text).then(
        (result) => {
          if (editor.read().reading === request) {
            editor.update({ preview: { explain: result, text }, reading: null, refusal: null });
          }
        },
        (thrown: unknown) => {
          if (editor.read().reading === request) {
            editor.update({ reading: null, refusal: { error: messageOf(thrown), text } });
          }
        },
      );
    },
    [editor, explain],
  );
  // A crontab expression needs no model: it is read once the typing rests, words wait for Explain.
  useEffect(() => {
    if (key === "" || previewFresh(editor.read().preview, key) || checkSchedule(key) !== null) {
      return;
    }
    const timer = setTimeout(() => read(key), AUTO_EXPLAIN_MS);
    return () => clearTimeout(timer);
  }, [editor, key, read]);
  return read;
}

/** Keep an unchanged stored override when editing another field, even if it is no longer listed. */
function modelProblem({ draft, schedule }: EditorState, models: Models | undefined): string | null {
  const { model } = draft;
  const saved = schedule?.modelChoice;
  if (
    model === null ||
    typeof model === "string" ||
    (saved?.model === model.model && saved.thinking === model.thinking)
  ) {
    return null;
  }
  return isModelPairAvailable(model.model, model.thinking, models?.models, models?.efforts)
    ? null
    : "Choose an available model and effort, or use the role's default.";
}

/**
 * The When text is read by overlordd: on demand for words, and on its own once a crontab expression rests in the field.
 * Save uses a matching preview and leaves the form open if the draft changed in flight.
 */
export function useScheduleForm({
  project,
  schedule,
  editor: suppliedEditor,
  models,
  onSaved,
}: {
  readonly project: string;
  readonly schedule: UserSchedule | null;
  readonly editor: ScheduleEditor | undefined;
  readonly models: Models | undefined;
  readonly onSaved: (saved: UserSchedule) => void;
}): ScheduleFormState {
  const queryClient = useQueryClient();
  const [editor] = useState(() => suppliedEditor ?? createScheduleEditor(schedule));
  const current = useSyncExternalStore(editor.subscribe, editor.read);
  const { draft, pendingSelection, preview, reading, refusal, saveError, saving } = current;
  const modelError = modelProblem(current, models);
  const modelBlocker =
    pendingSelection !== null
      ? "Finish choosing the model and effort."
      : modelError === null
        ? null
        : "Fix the model choice to save.";
  const key = whenKey(draft.when);
  const read = useScheduleReading(project, editor, key);
  // Adopt the returned identity before the invalidated list can make the row editable.
  const save = useScheduleSave(project, editor.acknowledge);
  return {
    blocker: saveBlocker(draft, preview) ?? modelBlocker,
    draft,
    explain: () => read(key),
    explainError: refusal !== null && refusal.text === key ? refusal.error : null,
    explaining: reading !== null,
    modelError,
    pendingSelection,
    preview,
    save: () => {
      const current = editor.read();
      if (
        current.saving ||
        current.pendingSelection !== null ||
        !previewFresh(current.preview, current.draft.when) ||
        saveBlocker(current.draft, current.preview) !== null ||
        // A catalog response can land before React commits the new disabled state.
        modelProblem(current, queryClient.getQueryData(modelsQuery.queryKey)) !== null
      ) {
        return;
      }
      editor.update({ saveError: null, saving: true });
      void save({
        input: inputOf(current.draft, current.preview),
        name: current.schedule?.name ?? null,
      }).then(
        (saved) => {
          editor.update({ saving: false });
          if (editor.read().draftVersion === current.draftVersion) {
            onSaved(saved);
          }
        },
        (thrown: unknown) => editor.update({ saveError: messageOf(thrown), saving: false }),
      );
    },
    saveError,
    saving,
    set: (change) => {
      const current = editor.read();
      editor.update({
        draft: { ...current.draft, ...change },
        draftVersion: current.draftVersion + 1,
        enabledTouched: current.enabledTouched || change.enabled !== undefined,
      });
    },
    setPendingSelection: (pendingSelection) => {
      const current = editor.read();
      if (current.pendingSelection?.model !== pendingSelection?.model) {
        editor.update({ draftVersion: current.draftVersion + 1, pendingSelection });
      }
    },
    stale: preview !== null && !previewFresh(preview, draft.when),
  };
}
