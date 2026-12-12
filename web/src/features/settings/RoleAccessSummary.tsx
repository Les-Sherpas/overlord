import type { SettingRow } from "@overlord/api/client/types.gen";
import type { AccessSummary } from "@overlord/core/settings/access";
import { useRoleAccessSummary } from "@overlord/core/settings/accessCatalog";
import { Button } from "@/components/ui/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { PART_HEADING } from "./Row";

function Cell({
  summary,
  failed,
}: {
  readonly summary: AccessSummary | null;
  readonly failed: boolean;
}) {
  if (summary === null) {
    return <span className="text-muted-foreground">{failed ? "Not read" : "Reading…"}</span>;
  }
  return (
    <div className="flex flex-col gap-0.5">
      <span className="whitespace-nowrap font-medium">{summary.headline}</span>
      {summary.listed === null ? null : (
        <span className="text-muted-foreground text-xs [overflow-wrap:break-word]">
          {summary.listed === "allowed" ? "Allowed" : "Kept out"}: {summary.names.join(", ")}
        </span>
      )}
      {summary.unknown.length === 0 ? null : (
        <span className="text-muted-foreground text-xs [overflow-wrap:break-word]">
          Not installed: {summary.unknown.join(", ")}
        </span>
      )}
    </div>
  );
}

/**
 * What each role starts with, at a glance: its MCP servers and its skills as the settings below hold them, read against
 * what is installed now, and the running sessions still on what they started with.
 */
export function RoleAccessSummary({
  project,
  rows,
}: {
  readonly project: string;
  readonly rows: readonly SettingRow[];
}) {
  const { lines, error, retry, retrying } = useRoleAccessSummary(project, rows);
  return (
    <div className="flex flex-col gap-2">
      <h3 className={PART_HEADING}>What each role starts with</h3>
      {error === null ? null : (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 px-1 text-sm">
          <span className="text-muted-foreground">
            The installed servers and skills could not be read: {error}
          </span>
          <Button disabled={retrying} onClick={retry} size="sm" variant="outline">
            {retrying ? "Reading…" : "Try again"}
          </Button>
        </div>
      )}
      <div className="overflow-hidden rounded-xl border bg-card">
        <Table aria-label="What each role starts with">
          <TableHeader>
            <TableRow>
              <TableHead scope="col">Role</TableHead>
              <TableHead scope="col">MCP servers</TableHead>
              <TableHead scope="col">Skills</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {lines.map((line) => (
              <TableRow key={line.role}>
                <TableHead
                  className="h-auto whitespace-normal px-3 py-2 align-top font-medium text-foreground text-sm normal-case tracking-normal"
                  scope="row"
                >
                  <div className="flex flex-col gap-0.5">
                    <span>{line.title}</span>
                    {line.awaitingRestart.length === 0 ? null : (
                      <span className="font-normal text-muted-foreground text-xs [overflow-wrap:break-word]">
                        Still on the access they started with: {line.awaitingRestart.join(", ")}.
                        They get this one at their next start.
                      </span>
                    )}
                  </div>
                </TableHead>
                <TableCell className="align-top whitespace-normal">
                  <Cell failed={error !== null} summary={line.mcp} />
                </TableCell>
                <TableCell className="align-top whitespace-normal">
                  <Cell failed={error !== null} summary={line.skills} />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      <p className="max-w-[65ch] px-1 text-muted-foreground text-xs">
        A change applies at the next start of a session, a restart of Overlord included; a running
        session keeps what it started with until then. Overlord's own MCP server is always loaded.
      </p>
    </div>
  );
}
