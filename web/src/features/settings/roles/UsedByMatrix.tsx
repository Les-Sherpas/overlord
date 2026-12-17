/**
 * The Shared group's overview: every part by every role, each cell the part's place in that role's stack, the shared
 * parts first, then each role's own. Read-only: a part's page or a role's stack changes who reads what, under its
 * confirm. A shared part's name opens its page; a role's own part opens its role.
 */
import type { PartSummaryV1, Profile, RoleV1 } from "@overlord/api/client/types.gen";
import { roleName } from "@overlord/core/prompts/roles";
import { type UsedByRow, usedByMatrix } from "@overlord/core/prompts/sharedParts";
import { Button } from "@/components/ui/button";
import { usedByMatrixText } from "./UsedByMatrix.i18n";

const HEAD = "px-3 py-2 font-medium text-muted-foreground text-xs";

function Rows({
  label,
  rows,
  columns,
  onOpen,
}: {
  readonly label: string;
  readonly rows: readonly UsedByRow[];
  readonly columns: number;
  readonly onOpen: (part: PartSummaryV1) => void;
}) {
  return (
    <tbody>
      <tr className="border-b bg-muted/40">
        <th
          className={`${HEAD} text-left uppercase tracking-[0.08em]`}
          colSpan={columns}
          scope="rowgroup"
        >
          {label}
        </th>
      </tr>
      {rows.map(({ part, places }) => (
        <tr className="border-b last:border-b-0" data-part={part.id} key={part.id}>
          <th className="px-3 py-1 text-left font-normal" scope="row">
            <Button className="-ml-2" onClick={() => onOpen(part)} size="xs" variant="link">
              {part.title}
            </Button>
          </th>
          {places.map((place, i) => (
            <td
              className="px-2 py-1 text-center font-mono text-xs tabular-nums"
              // The columns are the roles, in order: a place's index is its role.
              // biome-ignore lint/suspicious/noArrayIndexKey: see above
              key={i}
            >
              {place === null ? (
                <>
                  <span aria-hidden="true" className="text-subtle-foreground">
                    ·
                  </span>
                  <span className="sr-only">{usedByMatrixText("notRead")}</span>
                </>
              ) : (
                place
              )}
            </td>
          ))}
          <td className="px-3 py-1 text-right font-mono text-xs tabular-nums">
            {part.usedBy.length}
          </td>
        </tr>
      ))}
    </tbody>
  );
}

export function UsedByMatrix({
  parts,
  roles,
  onPart,
  onRole,
}: {
  readonly parts: readonly PartSummaryV1[];
  readonly roles: readonly RoleV1[];
  readonly onPart: (part: string) => void;
  readonly onRole: (role: Profile) => void;
}) {
  const rows = usedByMatrix(
    parts,
    roles.map((r) => r.role),
  );
  const open = (part: PartSummaryV1) =>
    part.scope === "shared" || part.role === null ? onPart(part.id) : onRole(part.role);
  return (
    <section aria-label={usedByMatrixText("usedBy")} className="flex min-w-0 flex-1 flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h3 className="font-semibold text-base">{usedByMatrixText("usedBy")}</h3>
        <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
          {usedByMatrixText("intro")}
        </p>
      </div>
      <div className="overflow-x-auto rounded-md border bg-card">
        <table className="w-full min-w-max border-collapse text-sm">
          <caption className="sr-only">{usedByMatrixText("caption")}</caption>
          <thead>
            <tr className="border-b">
              <th className={`${HEAD} text-left`} scope="col">
                {usedByMatrixText("part")}
              </th>
              {roles.map((r) => (
                <th className={`${HEAD} text-center`} key={r.role} scope="col">
                  {roleName(r)}
                </th>
              ))}
              <th className={`${HEAD} text-right`} scope="col">
                {usedByMatrixText("roles")}
              </th>
            </tr>
          </thead>
          <Rows
            columns={roles.length + 2}
            label={usedByMatrixText("shared")}
            onOpen={open}
            rows={rows.filter((r) => r.part.scope === "shared")}
          />
          <Rows
            columns={roles.length + 2}
            label={usedByMatrixText("own")}
            onOpen={open}
            rows={rows.filter((r) => r.part.scope === "local")}
          />
        </table>
      </div>
    </section>
  );
}
