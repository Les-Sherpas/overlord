import type {
  CronExplain,
  SessionModel,
  UserSchedule,
  UserScheduleInput,
} from "@overlord/api/client/types.gen";
import { modelSelection } from "../models";

/** Most characters a schedule's title takes. */
export const TITLE_MAX = 80;

/** What the Add / Edit form holds: the text of each field, as the user typed it. */
export type ScheduleDraft = {
  readonly title: string;
  /** The ticket role: `worker`, `documentalist` or a custom role, as `GET /api/schedules` lists them. */
  readonly profile: string;
  /** The exact model and effort, an untouched legacy selector, or null for the role's runtime default. */
  readonly model: SessionModel | string | null;
  /** The clone each run works in, as typed (a path, `owner/name` or a clone's name); empty for the workspace's. */
  readonly repo: string;
  /** The When field: plain words (English or French) or a crontab expression. */
  readonly when: string;
  readonly prompt: string;
  readonly enabled: boolean;
};

/** overlordd's reading of the When text, with the text it read. */
export type Preview = { readonly text: string; readonly explain: CronExplain };

/** The form for a new schedule (`schedule` null: started on, as a worker on the default model), or `schedule` as stored. */
export function draftOf(schedule: UserSchedule | null): ScheduleDraft {
  if (schedule === null) {
    return {
      enabled: true,
      model: null,
      profile: "worker",
      prompt: "",
      repo: "",
      title: "",
      when: "",
    };
  }
  return {
    enabled: schedule.enabled,
    model: schedule.modelChoice ?? schedule.model,
    profile: schedule.profile,
    prompt: schedule.prompt,
    repo: schedule.repo ?? "",
    title: schedule.title,
    when: schedule.schedule,
  };
}

/** The When text as it is explained and compared: its outer spaces dropped. */
export function whenKey(when: string): string {
  return when.trim();
}

/** Whether `preview` reads the When text as it stands now; a changed text needs explaining again. */
export function previewFresh(preview: Preview | null, when: string): preview is Preview {
  return preview !== null && preview.text === whenKey(when);
}

/** Why the form cannot be saved as it stands, in the words the Save button's hint says; null when it can. */
export function saveBlocker(draft: ScheduleDraft, preview: Preview | null): string | null {
  if (draft.title.trim() === "") {
    return "Give it a title.";
  }
  if (draft.title.trim().length > TITLE_MAX) {
    return `Keep the title to ${TITLE_MAX} characters.`;
  }
  if (whenKey(draft.when) === "") {
    return "Say when it runs.";
  }
  if (!previewFresh(preview, draft.when)) {
    return "Explain the schedule first, so you see when it runs.";
  }
  if (draft.prompt.trim() === "") {
    return "Write the prompt it runs.";
  }
  return null;
}

/** The body a save sends: the cron overlordd read from the When text, never the words themselves. */
export function inputOf(draft: ScheduleDraft, preview: Preview): UserScheduleInput {
  const { model } = draft;
  return {
    enabled: draft.enabled,
    ...(model !== null && typeof model !== "string"
      ? { model: modelSelection(model.model, model.thinking), modelChoice: model }
      : { model }),
    profile: draft.profile,
    prompt: draft.prompt,
    repo: draft.repo.trim() === "" ? null : draft.repo.trim(),
    schedule: preview.explain.schedule,
    title: draft.title.trim(),
  };
}
