import type { SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useRoleAccess } from "@overlord/api/settings/roleAccess";
import { type AccessKind, type RoleAccessLine, roleAccessLines } from "./access";

/**
 * The names installed for `kind`: the MCP servers of `mcp.json` (Overlord's own left out, always loaded) or the skills
 * omp lists, from `project`'s Role access read. `names` is undefined until it is read; `error` says why it could not be.
 */
export function useAccessCatalog(
  project: string,
  kind: AccessKind,
): {
  readonly names: readonly string[] | undefined;
  readonly error: string | null;
} {
  const read = useRoleAccess(project);
  const names = kind === "mcp" ? read.data?.servers : read.data?.skills;
  return { error: read.error === null ? null : messageOf(read.error), names };
}

/**
 * The summary of the roles' access (`rows`: the Role access rows) with each role's running sessions that await a
 * restart, read again as a setting, a server or a skill changes. While the read fails, `error` says why and `retry`
 * reads it again (`retrying` while it does).
 */
export function useRoleAccessSummary(
  project: string,
  rows: readonly SettingRow[],
): {
  readonly lines: RoleAccessLine[];
  readonly error: string | null;
  readonly retry: () => void;
  readonly retrying: boolean;
} {
  const read = useRoleAccess(project);
  const lines = roleAccessLines(
    rows,
    { mcp: read.data?.servers, skills: read.data?.skills },
    read.data?.sessions,
  );
  return {
    error: read.error === null ? null : messageOf(read.error),
    lines,
    retry: () => {
      void read.refetch();
    },
    retrying: read.isFetching,
  };
}
