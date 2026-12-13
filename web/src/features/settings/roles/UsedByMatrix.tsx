/**
 * The Shared group's overview: every part by every role, each cell the part's place in that role's stack. Read-only:
 * a part's page or a role's stack changes who reads what, under its confirm.
 */
import type { PartSummaryV1, Profile, RoleV1 } from "@overlord/api/client/types.gen";
import { roleName } from "@overlord/core/prompts/roles";
import { usedByMatrix } from "@overlord/core/prompts/sharedParts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";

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
  return (
    <section aria-label="Used by" className="flex min-w-0 flex-1 flex-col gap-3">
      <div className="flex flex-col gap-1">
        <h3 className="font-semibold text-base">Used by</h3>
        <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
          Which role reads which part, and where: a number is the part's place in the role's stack.
          To change it, open a shared part's page or a role's stack.
        </p>
      </div>
      <div className="overflow-x-auto rounded-md border bg-card">
        <table className="w-full min-w-max border-collapse text-sm">
          <caption className="sr-only">Each part's place in each role's stack</caption>
          <thead>
            <tr className="border-b">
              <th
                className="px-3 py-2 text-left font-medium text-muted-foreground text-xs"
                scope="col"
              >
                Part
              </th>
              {roles.map((r) => (
                <th className="px-2 py-1 text-center font-medium text-xs" key={r.role} scope="col">
                  <Button onClick={() => onRole(r.role)} size="xs" variant="ghost">
                    {roleName(r)}
                  </Button>
                </th>
              ))}
              <th
                className="px-3 py-2 text-right font-medium text-muted-foreground text-xs"
                scope="col"
              >
                Roles
              </th>
            </tr>
          </thead>
          <tbody>
            {rows.map(({ part, places }) => (
              <tr className="border-b last:border-b-0" data-part={part.id} key={part.id}>
                <th className="px-3 py-1.5 text-left font-normal" scope="row">
                  <span className="flex items-center gap-2">
                    {part.scope === "shared" ? (
                      <Button
                        className="-ml-2"
                        onClick={() => onPart(part.id)}
                        size="xs"
                        variant="link"
                      >
                        {part.title}
                      </Button>
                    ) : (
                      <span className="text-muted-foreground">{part.title}</span>
                    )}
                    {part.scope === "shared" ? <Badge variant="outline">shared</Badge> : null}
                  </span>
                </th>
                {places.map((place, i) => (
                  <td
                    className="px-2 py-1.5 text-center font-mono text-xs tabular-nums"
                    // The columns are the roles, in order: a place's index is its role.
                    // biome-ignore lint/suspicious/noArrayIndexKey: see above
                    key={i}
                  >
                    {place === null ? (
                      <>
                        <span aria-hidden="true" className="text-subtle-foreground">
                          ·
                        </span>
                        <span className="sr-only">not read</span>
                      </>
                    ) : (
                      place
                    )}
                  </td>
                ))}
                <td className="px-3 py-1.5 text-right font-mono text-xs tabular-nums">
                  {part.usedBy.length}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
