import { queryOptions } from "@tanstack/react-query";
import { getApiRestartQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiRestart, postApiRestart } from "../client/sdk.gen";
import type { RestartStatus } from "../client/types.gen";
import { sdkQuery } from "../query";

/**
 * When this overlordd started and why a restart is refused now. Read afresh each time the restart dialog opens: an
 * upgrade that started since must refuse it.
 */
export const restartQuery = queryOptions({
  ...sdkQuery(getApiRestart, getApiRestartQueryKey)(),
  staleTime: 0,
});

/** The user's restart of overlordd: it answers 202 with the `started_ts` of the run that goes down, or throws its refusal. */
export async function requestRestart(): Promise<RestartStatus> {
  return (await postApiRestart({ throwOnError: true })).data;
}

/**
 * The `started_ts` of the overlordd answering now, or null while none answers (the port is closed, a proxy in front of
 * it fails). The signal cancels only this status read, not the restart itself.
 */
export async function answeringStart(signal: AbortSignal): Promise<number | null> {
  try {
    return (await getApiRestart({ signal, throwOnError: true })).data.started_ts;
  } catch {
    return null;
  }
}
