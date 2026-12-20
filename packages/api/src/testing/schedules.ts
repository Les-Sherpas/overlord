import type {
  CronExplain,
  ScheduleRole,
  ScheduleRun,
  SchedulesList,
  UserSchedule,
} from "../client/types.gen";

/** The roles a schedule may run as, as `GET /api/schedules` lists them: the two built-ins, then a custom role. */
export const SCHEDULE_ROLES: readonly ScheduleRole[] = [
  {
    about: "Changes code: a worktree, a branch and a pull request through the merge queue.",
    default_model: "mimic/claude-sonnet-5-5",
    id: "worker",
    label: "worker",
  },
  {
    about: "Reports, research, documents: no pull request.",
    default_model: "mimic/claude-haiku-5-5",
    id: "documentalist",
    label: "documentalist",
  },
  {
    about: "runs a task: no repository, no pull request",
    default_model: "mimic/claude-haiku-5-5",
    id: "generic",
    label: "generic",
  },
];

/** A run of a user schedule, dispatched unless `over` says otherwise. */
export function scheduleRun(
  over: Partial<ScheduleRun> & Pick<ScheduleRun, "id" | "at">,
): ScheduleRun {
  return { error: null, session: null, status: "dispatched", ticket: null, ...over };
}

/** A user schedule, on, with no run yet unless `over` says otherwise. */
export function userSchedule(
  over: Partial<UserSchedule> & Pick<UserSchedule, "name" | "title">,
): UserSchedule {
  return {
    created: "2027-01-10T08:00:00Z",
    enabled: true,
    last_run: null,
    model: null,
    next_run: null,
    profile: "documentalist",
    prompt: "Summarise yesterday's merged pull requests.",
    proposed_by: null,
    repo: null,
    runs: [],
    schedule: "0 9 * * 1-5",
    updated: "2027-01-10T08:00:00Z",
    ...over,
  };
}

/** `GET /api/schedules`' body. */
export function schedulesList(schedules: readonly UserSchedule[]): SchedulesList {
  return { roles: [...SCHEDULE_ROLES], schedules: [...schedules] };
}

/** `POST /api/schedules/explain`'s answer for `schedule`: five weekday mornings from 2027-01-18. */
export function explained(
  schedule: string,
  words: string,
  source: CronExplain["source"] = "model",
): CronExplain {
  return {
    next: [
      "2027-01-18T09:00:00+01:00",
      "2027-01-19T09:00:00+01:00",
      "2027-01-20T09:00:00+01:00",
      "2027-01-21T09:00:00+01:00",
      "2027-01-22T09:00:00+01:00",
    ],
    schedule,
    source,
    words,
  };
}
