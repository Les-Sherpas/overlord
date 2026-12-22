import { queryOptions, useMutation, useQueryClient } from "@tanstack/react-query";
import { getApiSchedulesQueryKey } from "./client/@tanstack/react-query.gen";
import {
  deleteApiSchedulesByName,
  getApiSchedules,
  postApiSchedules,
  postApiSchedulesByNamePause,
  postApiSchedulesByNameResume,
  postApiSchedulesByNameRun,
  postApiSchedulesExplain,
  putApiSchedulesByName,
} from "./client/sdk.gen";
import type { CronExplain, UserSchedule, UserScheduleInput } from "./client/types.gen";
import { sdkQuery } from "./query";
import { snapshotQuery } from "./snapshot";

const readSchedules = sdkQuery(getApiSchedules, getApiSchedulesQueryKey);

/** `GET /api/schedules`: the user's schedules (rows whose action is `schedule.dispatch`) and the roles one may run. */
export function schedulesQuery(project: string) {
  return queryOptions(readSchedules({ query: { project } }));
}

/** What a schedule write makes stale: the user's schedules, and the snapshot whose `crons` lists every row. */
function useInvalidateSchedules(project: string): () => Promise<void> {
  const queryClient = useQueryClient();
  return async () => {
    await Promise.all(
      [schedulesQuery(project).queryKey, snapshotQuery(project).queryKey].map((queryKey) =>
        queryClient.invalidateQueries({ queryKey }),
      ),
    );
  };
}

/** The stored schedule and the order in which the user submitted its write. */
export type ScheduleAcknowledgement = (schedule: UserSchedule, order: number) => void;

// Saves and toggles share submission order even though their replies can arrive in either order.
let scheduleWriteOrder = 0;

/** The one-step writes on a user schedule, by name; each throws overlordd's refusal and re-reads the list once done. */
export type ScheduleWrites = {
  /** Orders the toggle at submission, then hands the panel action its request. */
  readonly toggle: (name: string, enabled: boolean) => () => Promise<UserSchedule>;
  readonly runNow: (name: string) => Promise<unknown>;
  /** Acknowledges a successful deletion before the list refresh. */
  readonly remove: (name: string, onConfirmed?: () => void) => Promise<unknown>;
};

/**
 * `POST /api/schedules/{name}/pause|resume|run` and `DELETE /api/schedules/{name}` in `project`, each followed by a
 * re-read of what it changed (whether it went through or not), so the page draws the row as overlordd holds it.
 */
export function useScheduleWrites(
  project: string,
  onToggled?: ScheduleAcknowledgement,
): ScheduleWrites {
  const invalidate = useInvalidateSchedules(project);
  const settled = async <T>(
    write: Promise<{ readonly data: T }>,
    onConfirmed?: (data: T) => void,
  ): Promise<T> => {
    try {
      const { data } = await write;
      onConfirmed?.(data);
      return data;
    } finally {
      await invalidate();
    }
  };
  const query = { project };
  return {
    remove: (name, onConfirmed) =>
      settled(deleteApiSchedulesByName({ path: { name }, query, throwOnError: true }), onConfirmed),
    runNow: (name) =>
      settled(postApiSchedulesByNameRun({ path: { name }, query, throwOnError: true })),
    toggle: (name, enabled) => {
      const order = ++scheduleWriteOrder;
      const write = enabled ? postApiSchedulesByNameResume : postApiSchedulesByNamePause;
      return () =>
        settled(write({ path: { name }, query, throwOnError: true }), (schedule) =>
          onToggled?.(schedule, order),
        );
    },
  };
}

/** A save of the form: a new schedule (`name` null) or the schedule `name` rewritten. */
export type ScheduleSave = { readonly name: string | null; readonly input: UserScheduleInput };

/**
 * `POST /api/schedules` (a new one) or `PUT /api/schedules/{name}` (an edit) in `project`. The mutation's error is
 * overlordd's refusal, in its words; `onSaved` gets the schedule as stored and the client's write order.
 */
export function useScheduleSave(
  project: string,
  onSaved: ScheduleAcknowledgement,
): (save: ScheduleSave) => Promise<UserSchedule> {
  const invalidate = useInvalidateSchedules(project);
  const { mutateAsync } = useMutation({
    mutationFn: async ({ name, input }: ScheduleSave & { readonly order: number }) => {
      const query = { project };
      const answer =
        name === null
          ? await postApiSchedules({ body: input, query, throwOnError: true })
          : await putApiSchedulesByName({ body: input, path: { name }, query, throwOnError: true });
      return answer.data;
    },
    onSettled: invalidate,
    onSuccess: (saved, { order }) => onSaved(saved, order),
  });
  return ({ name, input }) => mutateAsync({ name, input, order: ++scheduleWriteOrder });
}

/**
 * `POST /api/schedules/explain`: plain words (English or French) or a crontab expression read as a cron, with its
 * sentence and next five fire times. The mutation's error is overlordd's refusal (a text it could not read).
 */
export function useCronExplain(project: string) {
  return useMutation({
    mutationFn: async (text: string): Promise<CronExplain> =>
      (await postApiSchedulesExplain({ body: { text }, query: { project }, throwOnError: true }))
        .data,
  });
}
