/**
 * A shared part's page in the Shared group: what it is (who wrote it, its revision), every role with whether and where
 * it reads the part (each with its include, exclude or fork), then the part's text in the same editor a role's stack
 * opens in place, under the same blast-radius panel and confirm. A part the workspace made can be deleted.
 */

import type { PartSummaryV1, Profile, RoleV1 } from "@overlord/api/client/types.gen";
import { DraftsContext } from "@overlord/core/prompts/drafts";
import {
  countsText,
  deleteWords,
  forkWords,
  includeWords,
  roleName,
  roleNames,
} from "@overlord/core/prompts/roles";
import {
  COMMON_PART,
  isGeneratedPart,
  isOptionalShared,
  partFacts,
  sharedPosition,
  withInclude,
  withoutInclude,
} from "@overlord/core/prompts/sharedParts";
import { ordinal } from "@overlord/core/roles/board";
import { useContext } from "react";
import { Badge } from "@/components/atoms/Badge";
import { Button } from "@/components/atoms/Button";
import { SectionHeading } from "@/components/atoms/SectionHeading";
import { ROW_LIST } from "../Row";
import { type StartChange, useChangeFlow } from "./ChangeFlow";
import { PartEditor } from "./PartEditor";
import { readersOf } from "./RoleStack";
import { sessionsWord } from "./sessionsWord";

/** One role on a shared part's page: where it reads the part, and what it can do about it. */
function ReaderRow({
  part,
  role,
  busy,
  onRole,
  onStart,
}: {
  readonly part: PartSummaryV1;
  readonly role: RoleV1;
  readonly busy: boolean;
  readonly onRole: (role: Profile) => void;
  readonly onStart: StartChange;
}) {
  const at = role.stack.find((i) => i.part === part.id);
  const title = roleName(role);
  const optional = isOptionalShared(part);
  let where: string;
  if (at === undefined) {
    where = "does not read it";
  } else if (part.id === COMMON_PART) {
    where = "reads it first, always";
  } else {
    where = `reads it ${ordinal(at.position)}`;
  }
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2" data-role={role.role}>
      <Button
        aria-label={`Open ${title}`}
        className="-ml-2"
        onClick={() => onRole(role.role)}
        size="dense"
        variant="link"
      >
        {title}
      </Button>
      <span className="text-muted-foreground text-xs tabular-nums">
        {where}
        {at !== undefined && at.disabledRules.length > 0
          ? ` · ${at.disabledRules.length} rule${at.disabledRules.length === 1 ? "" : "s"} off here`
          : ""}
      </span>
      <span className="ml-auto flex flex-wrap gap-2">
        {at === undefined ? (
          <Button
            aria-label={`Include in ${title}`}
            disabled={busy}
            onClick={() =>
              onStart(
                {
                  includes: withInclude(
                    role.stack,
                    part.id,
                    sharedPosition(role.stack, "beforeOwn"),
                  ),
                  on: "stack",
                  revision: role.revision,
                  role: role.role,
                },
                () => includeWords(part.title, title, true),
              )
            }
            size="dense"
            variant="outline"
          >
            Include
          </Button>
        ) : null}
        {at !== undefined && optional ? (
          <>
            <Button
              aria-label={`Fork for ${title}`}
              disabled={busy}
              onClick={() =>
                onStart(
                  { change: { op: "fork", role: role.role }, on: "part", part: part.id },
                  () => forkWords(part.title, title),
                )
              }
              size="dense"
              variant="outline"
            >
              Fork
            </Button>
            <Button
              aria-label={`Exclude from ${title}`}
              disabled={busy}
              onClick={() =>
                onStart(
                  {
                    includes: withoutInclude(role.stack, part.id),
                    on: "stack",
                    revision: role.revision,
                    role: role.role,
                  },
                  () => includeWords(part.title, title, false),
                )
              }
              size="dense"
              variant="ghost"
            >
              Exclude
            </Button>
          </>
        ) : null}
      </span>
    </li>
  );
}

export function SharedPartPage({
  project,
  part,
  roles,
  onRole,
}: {
  readonly project: string;
  readonly part: PartSummaryV1;
  readonly roles: readonly RoleV1[];
  readonly onRole: (role: Profile) => void;
}) {
  const drafts = useContext(DraftsContext);
  const titles = roleNames(roles);
  // A fork from here keeps the drafts on this part: they were typed for every role reading it, not the one forking.
  const flow = useChangeFlow({ project, titles });
  // A deleted part leaves no draft for a later part of its id.
  const removal = useChangeFlow({ onSaved: () => drafts?.drop(part.id), project, titles });
  const readers = readersOf("shared", part, roles, null);
  const generated = isGeneratedPart(part);
  return (
    <section aria-label={part.title} className="flex min-w-0 flex-1 flex-col gap-4">
      <div className="flex flex-col gap-1">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <h3 className="font-semibold text-base">{part.title}</h3>
          <Badge variant="outline">shared</Badge>
          <span className="text-muted-foreground text-xs tabular-nums">
            {generated ? "generated by Overlord, read-only" : partFacts(part)}
          </span>
        </div>
        <p className="text-muted-foreground text-xs tabular-nums">
          Used by {readers.roles.length === 1 ? "1 role" : `${readers.roles.length} roles`} ·{" "}
          {sessionsWord(readers.sessions)} · {countsText(part, 0)}
        </p>
      </div>
      <section aria-label="Roles reading it" className="flex flex-col gap-1.5">
        <SectionHeading as="h4" className="px-1" size="2xs" tracking="wide">
          Used by
        </SectionHeading>
        <ul className={ROW_LIST}>
          {roles.map((r) => (
            <ReaderRow
              busy={flow.busy}
              key={r.role}
              onRole={onRole}
              onStart={flow.start}
              part={part}
              role={r}
            />
          ))}
        </ul>
        {flow.problem}
      </section>
      <section aria-label="Its text" className="flex flex-col gap-1.5">
        <SectionHeading as="h4" className="px-1" size="2xs" tracking="wide">
          Text
        </SectionHeading>
        <div className={ROW_LIST}>
          <PartEditor id={part.id} off={[]} project={project} readers={readers} />
        </div>
      </section>
      {part.owner === "workspace" ? (
        <div className="flex flex-col items-start gap-1">
          <Button
            disabled={removal.busy}
            onClick={() =>
              removal.start({ change: { op: "delete" }, on: "part", part: part.id }, (p) =>
                deleteWords(part.title, p.blast.roles.length),
              )
            }
            variant="ghost"
          >
            Delete the part
          </Button>
          <p className="text-muted-foreground text-xs">
            Every role stops reading it; its history is kept.
          </p>
        </div>
      ) : null}
      {removal.problem}
      {flow.dialog}
      {removal.dialog}
    </section>
  );
}
