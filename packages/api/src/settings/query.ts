import { type QueryClient, useQuery } from "@tanstack/react-query";
import {
  getApiSettingsAllowlistsBySourceQueryKey,
  getApiSettingsQueryKey,
} from "../client/@tanstack/react-query.gen";
import { getApiSettings, getApiSettingsAllowlistsBySource } from "../client/sdk.gen";
import { sdkQuery } from "../query";
import { invalidateRoleAccess } from "./roleAccess";

const readSettings = sdkQuery(getApiSettings, getApiSettingsQueryKey);

/** The tabs, sections and rows; every write invalidates them through `settingsQuery(project).queryKey`. */
export function settingsQuery(project: string) {
  return readSettings({ query: { project } });
}

/**
 * Reads the settings of `project` again: another row's `when`, a secret's mask or a scout's list may have moved, and
 * the Role access read says whether the running sessions run what is saved now.
 */
export async function invalidateSettings(queryClient: QueryClient, project: string): Promise<void> {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: settingsQuery(project).queryKey }),
    invalidateRoleAccess(queryClient),
  ]);
}

/** The state of the key that seals secrets, as the settings carry it on one row; undefined while unread or keyless. */
export function useSettingsKeyState(project: string) {
  return useQuery({
    ...settingsQuery(project),
    select: (data) => data.rows.find((r) => r.key !== undefined)?.key?.state,
  }).data;
}

/** One row of the settings of `project` by id, kept current as they are read again; undefined while unread or absent. */
export function useSettingsRow(project: string, id: string) {
  return useQuery({
    ...settingsQuery(project),
    select: (data) => data.rows.find((r) => r.id === id),
  }).data;
}

/** An allowlist row's chats, listed and available: `allowlistQuery({ path: { source } })`. */
export const allowlistQuery = sdkQuery(
  getApiSettingsAllowlistsBySource,
  getApiSettingsAllowlistsBySourceQueryKey,
);
