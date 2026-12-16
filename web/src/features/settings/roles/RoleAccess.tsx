/**
 * A role's Access tab: its server-browser switch and, for its MCP servers and its skills, the setting (a mode and the names as chips, typed with
 * autocomplete) and under it, name by name, what the role is allowed and what it is not; then its overlord verbs, which
 * the role fixes, and omp's own tools, which no setting filters.
 */
import type { RoleV1 } from "@overlord/api/client/types.gen";
import {
  type AccessKind,
  type Allowance,
  accessRowOf,
  accessWords,
  browserRowOf,
} from "@overlord/core/settings/access";
import { useRoleAllowance } from "@overlord/core/settings/accessCatalog";
import type { Shown } from "@overlord/core/settings/rows";
import { sectionId } from "@overlord/core/settings/sections";
import { cn } from "cn";
import { type ReactNode, useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { ROW_LIST, Row } from "../Row";

/** Past this many names, a list shows its first ones and a button for the rest. */
const SHOWN_AT_FIRST = 24;

const LIST_LABEL = "w-32 shrink-0 whitespace-nowrap text-muted-foreground text-xs leading-6";

/** One line of an allowance: its label and count, then its names as tokens (dashed when `quiet`) and `after`, or None. */
function Names({
  label,
  names,
  quiet = false,
  after = null,
}: {
  readonly label: string;
  readonly names: readonly string[];
  readonly quiet?: boolean;
  readonly after?: ReactNode;
}) {
  const [all, setAll] = useState(false);
  const id = useId();
  const shown = all ? names : names.slice(0, SHOWN_AT_FIRST);
  return (
    <div className="flex flex-col gap-1 sm:flex-row sm:gap-3">
      <span className={LIST_LABEL} id={id}>
        {label} <span className="tabular-nums">· {names.length}</span>
      </span>
      {names.length === 0 ? (
        <span className="text-muted-foreground text-sm leading-6">None</span>
      ) : (
        <div className="flex min-w-0 flex-1 flex-col items-start gap-1">
          <ul aria-labelledby={id} className="flex flex-wrap gap-1.5">
            {shown.map((name) => (
              <li
                className={cn(
                  "rounded-sm border px-1.5 py-0.5 font-mono text-xs [overflow-wrap:anywhere]",
                  quiet ? "border-dashed text-muted-foreground" : "bg-muted",
                )}
                key={name}
              >
                {name}
              </li>
            ))}
          </ul>
          {names.length > SHOWN_AT_FIRST ? (
            <Button
              aria-expanded={all}
              className="h-6 px-1.5 text-xs pointer-coarse:min-h-11"
              onClick={() => setAll(!all)}
              size="sm"
              variant="ghost"
            >
              {all ? "Show fewer" : `Show all ${names.length}`}
            </Button>
          ) : null}
          {after}
        </div>
      )}
    </div>
  );
}

/** What a role is allowed of one kind, under its setting; `null` while the installed names are read. */
function AllowanceLines({
  kind,
  allowance,
  failed,
  onSection,
}: {
  readonly kind: AccessKind;
  readonly allowance: Allowance | null;
  readonly failed: boolean;
  readonly onSection: (id: string) => void;
}) {
  const words = accessWords(kind);
  return (
    <li className="flex flex-col gap-2 bg-background/40 px-4 py-3">
      {allowance === null ? (
        <span className="text-muted-foreground text-sm">
          {failed ? `The installed ${words.many} could not be read.` : `Reading the ${words.many}…`}
        </span>
      ) : (
        <>
          <Names label="Allowed" names={allowance.allowed} />
          <Names label="Not allowed" names={allowance.notAllowed} quiet={true} />
          {allowance.off.length === 0 ? null : (
            <Names
              after={
                <span className="text-muted-foreground text-xs">
                  Off for every role, under{" "}
                  <Button
                    className="h-auto p-0 text-xs pointer-coarse:min-h-11"
                    onClick={() => onSection(sectionId(words.title))}
                    variant="link"
                  >
                    {words.title}
                  </Button>
                </span>
              }
              label="Turned off"
              names={allowance.off}
              quiet={true}
            />
          )}
          {allowance.unknown.length === 0 ? null : (
            <Names
              after={
                <span className="text-muted-foreground text-xs">
                  Named in the setting, matching nothing installed
                </span>
              }
              label="Not installed"
              names={allowance.unknown}
              quiet={true}
            />
          )}
        </>
      )}
    </li>
  );
}

export function RoleAccess({
  project,
  role,
  rows,
  onSection,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly rows: readonly Shown[];
  readonly onSection: (id: string) => void;
}) {
  const access = useRoleAllowance(
    project,
    role.role,
    rows.map((s) => s.row),
  );
  const failed = access.error !== null;
  return (
    <div className="flex flex-col gap-4">
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        What a {role.word}'s sessions start with, name by name. A change applies at a session's next
        start, a restart of Overlord included; a running session keeps what it started with until
        then.
      </p>
      {access.error === null ? null : (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
          <span className="text-muted-foreground">
            The installed servers and skills could not be read: {access.error}
          </span>
          <Button disabled={access.retrying} onClick={access.retry} size="sm" variant="outline">
            {access.retrying ? "Reading…" : "Try again"}
          </Button>
        </div>
      )}
      {access.awaitingRestart.length === 0 ? null : (
        <p className="max-w-[65ch] text-muted-foreground text-sm [overflow-wrap:break-word]">
          Still on the access they started with: {access.awaitingRestart.join(", ")}. They get this
          one at their next start.
        </p>
      )}
      {rows.map(({ row, label }) => {
        if (browserRowOf(row) !== null) {
          return (
            <ul aria-label="Server browser" className={ROW_LIST} key={row.id}>
              <Row label={label ?? "Server browser"} project={project} row={row} />
            </ul>
          );
        }
        const kind = accessRowOf(row)?.kind ?? "mcp";
        const words = accessWords(kind);
        return (
          <ul aria-label={words.title} className={ROW_LIST} key={row.id}>
            <Row label={label ?? words.title} project={project} row={row} />
            <AllowanceLines
              allowance={access[kind]}
              failed={failed}
              kind={kind}
              onSection={onSection}
            />
          </ul>
        );
      })}
      <ul aria-label="Overlord's verbs" className={ROW_LIST}>
        <li className="flex flex-col gap-0.5 px-4 py-3">
          <span className="font-semibold">Overlord's verbs</span>
          <span className="max-w-[40rem] font-sans text-pretty text-(length:--text-sm) text-muted-foreground leading-snug">
            The tools of Overlord's own MCP server, which every session loads. The role sets them:
            no setting changes them.
          </span>
        </li>
        <li className="@container flex flex-col gap-2 bg-background/40 px-4 py-3">
          {access.verbs === null ? (
            <span className="text-muted-foreground text-sm [overflow-wrap:break-word]">
              {access.verbsError !== null
                ? `The verbs could not be read: ${access.verbsError}`
                : failed
                  ? "The verbs could not be read."
                  : "Reading the verbs…"}
            </span>
          ) : (
            <>
              <div className="flex flex-col gap-1 sm:flex-row sm:gap-3">
                <span className={LIST_LABEL}>
                  Allowed <span className="tabular-nums">· {access.verbs.allowed.length}</span>
                </span>
                <ul
                  aria-label="Allowed verbs"
                  className="grid min-w-0 flex-1 gap-x-4 gap-y-1 text-sm @3xl:grid-cols-2"
                >
                  {access.verbs.allowed.map((v) => (
                    <li className="flex min-w-0 flex-col leading-snug" key={v.name}>
                      <code className="font-mono text-xs">{v.name}</code>
                      <span className="text-muted-foreground text-xs [overflow-wrap:break-word]">
                        {v.summary}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
              <Names label="Not allowed" names={access.verbs.notAllowed} quiet={true} />
            </>
          )}
        </li>
        <li className="flex flex-col gap-0.5 px-4 py-3">
          <span className="font-semibold">omp's own tools</span>
          <span className="max-w-[40rem] font-sans text-pretty text-(length:--text-sm) text-muted-foreground leading-snug">
            All of them: reading, editing and running files and commands. No setting filters them by
            role; Overlord's guard still checks each shell command a session runs.
          </span>
        </li>
      </ul>
    </div>
  );
}
