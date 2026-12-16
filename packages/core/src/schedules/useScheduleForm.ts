import type { UserSchedule } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useCronExplain, useScheduleSave } from "@overlord/api/schedules";
import { useEffect, useRef, useState } from "react";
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
  readonly save: () => void;
  readonly saving: boolean;
  /** overlordd's refusal of the last save; null otherwise. */
  readonly saveError: string | null;
};

/**
 * The Add / Edit form's state for `schedule` (null: a new one) in `project`. The When text is read by overlordd
 * (`POST /api/schedules/explain`): on demand for words, and on its own once a crontab expression rests in the field.
 * Only the newest reading lands, so a slow answer never replaces a newer one. Save sends the cron of a reading of the
 * text as it stands, and is off until there is one. `onSaved` runs once overlordd stored the schedule.
 */
export function useScheduleForm({
  project,
  schedule,
  onSaved,
}: {
  readonly project: string;
  readonly schedule: UserSchedule | null;
  readonly onSaved: (saved: UserSchedule) => void;
}): ScheduleFormState {
  const [draft, setDraft] = useState(() => draftOf(schedule));
  const [preview, setPreview] = useState<Preview | null>(null);
  const [refusal, setRefusal] = useState<{ readonly text: string; readonly error: string } | null>(
    null,
  );
  const [inFlight, setInFlight] = useState<string | null>(null);
  const latest = useRef(0);
  const explainer = useCronExplain(project);
  const saver = useScheduleSave(project, onSaved);
  const read = (text: string) => {
    if (text === "") {
      return;
    }
    latest.current += 1;
    const ask = latest.current;
    setInFlight(text);
    explainer.mutate(text, {
      onError: (thrown) => {
        if (ask === latest.current) {
          setRefusal({ error: messageOf(thrown), text });
        }
      },
      onSettled: () => {
        if (ask === latest.current) {
          setInFlight(null);
        }
      },
      onSuccess: (explain) => {
        if (ask === latest.current) {
          setPreview({ explain, text });
          setRefusal(null);
        }
      },
    });
  };
  const key = whenKey(draft.when);
  const fresh = previewFresh(preview, draft.when);
  // A crontab expression needs no model: it is read once the typing rests, words wait for Explain.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `read` is this render's; the text alone decides a reading.
  useEffect(() => {
    if (key === "" || fresh || checkSchedule(key) !== null) {
      return;
    }
    const timer = setTimeout(() => read(key), AUTO_EXPLAIN_MS);
    return () => clearTimeout(timer);
  }, [key]);
  const blocker = saveBlocker(draft, preview);
  return {
    blocker,
    draft,
    explain: () => read(key),
    explainError: refusal !== null && refusal.text === key ? refusal.error : null,
    explaining: inFlight !== null,
    preview,
    save: () => {
      if (blocker === null && fresh && !saver.isPending) {
        saver.mutate({ input: inputOf(draft, preview), name: schedule?.name ?? null });
      }
    },
    saveError: saver.isError ? messageOf(saver.error) : null,
    saving: saver.isPending,
    set: (change) => setDraft((was) => ({ ...was, ...change })),
    stale: preview !== null && !fresh,
  };
}
