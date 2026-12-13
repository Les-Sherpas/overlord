import type { Profile, SettingRow } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useRoleAccess } from "@overlord/api/settings/roleAccess";
import { type AccessKind, type RoleAllowance, roleAllowance } from "./access";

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
 * What `role` is allowed, name by name (`rows`: its access rows), read again as a setting, a server or a skill
 * changes. While the read fails, `error` says why and `retry` reads it again (`retrying` while it does).
 */
export function useRoleAllowance(
  project: string,
  role: Profile,
  rows: readonly SettingRow[],
): RoleAllowance & {
  readonly error: string | null;
  readonly retry: () => void;
  readonly retrying: boolean;
} {
  const read = useRoleAccess(project);
  return {
    ...roleAllowance(role, rows, read.data),
    error: read.error === null ? null : messageOf(read.error),
    retry: () => {
      void read.refetch();
    },
    retrying: read.isFetching,
  };
}
