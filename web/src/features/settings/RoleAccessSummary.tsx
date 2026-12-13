import type { SettingRow } from "@overlord/api/client/types.gen";
import type { AccessSummary } from "@overlord/core/settings/access";
import { useRoleAccessSummary } from "@overlord/core/settings/accessCatalog";
import { Button } from "@/components/ui/button";
import { PART_HEADING } from "./Row";

function Said({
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
      <span className="font-medium">{summary.headline}</span>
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
 * What one role's sessions start with, at a glance: its MCP servers and its skills as its rows below hold them, read
 * against what is installed now, and its running sessions still on what they started with. `rows`: the role's two
 * access rows.
 */
export function RoleAccessSummary({
  project,
  rows,
}: {
  readonly project: string;
  readonly rows: readonly SettingRow[];
}) {
  const { lines, error, retry, retrying } = useRoleAccessSummary(project, rows);
  const line = lines[0];
  if (line === undefined) {
    return null;
  }
  return (
    <section aria-label="What its sessions start with" className="flex flex-col gap-2">
      <h3 className={PART_HEADING}>What its sessions start with</h3>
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
      <dl className="grid grid-cols-[max-content_minmax(0,1fr)] gap-x-6 gap-y-3 rounded-md border bg-card px-4 py-3 text-sm">
        <dt className="text-muted-foreground">MCP servers</dt>
        <dd>
          <Said failed={error !== null} summary={line.mcp} />
        </dd>
        <dt className="text-muted-foreground">Skills</dt>
        <dd>
          <Said failed={error !== null} summary={line.skills} />
        </dd>
      </dl>
      {line.awaitingRestart.length === 0 ? null : (
        <p className="px-1 text-muted-foreground text-xs [overflow-wrap:break-word]">
          Still on the access they started with: {line.awaitingRestart.join(", ")}. They get this
          one at their next start.
        </p>
      )}
      <p className="max-w-[65ch] px-1 text-muted-foreground text-xs">
        A change applies at the next start of a session, a restart of Overlord included; a running
        session keeps what it started with until then. Overlord's own MCP server is always loaded.
      </p>
    </section>
  );
}
