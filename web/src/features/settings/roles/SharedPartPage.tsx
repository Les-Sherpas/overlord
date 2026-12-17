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
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { PART_HEADING, ROW_LIST } from "../Row";
import { type StartChange, useChangeFlow } from "./ChangeFlow";
import { PartEditor } from "./PartEditor";
import { readersOf } from "./RoleStack";
import { sharedPartPageText } from "./SharedPartPage.i18n";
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
    where = sharedPartPageText("notRead");
  } else if (part.id === COMMON_PART) {
    where = sharedPartPageText("readsFirst");
  } else {
    where = sharedPartPageText("readsAt", { place: ordinal(at.position) });
  }
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-1 px-4 py-2" data-role={role.role}>
      <Button
        aria-label={sharedPartPageText("open", { role: title })}
        className="-ml-2"
        onClick={() => onRole(role.role)}
        size="sm"
        variant="link"
      >
        {title}
      </Button>
      <span className="text-muted-foreground text-xs tabular-nums">
        {where}
        {at !== undefined && at.disabledRules.length > 0
          ? sharedPartPageText("rulesOff", { n: at.disabledRules.length })
          : ""}
      </span>
      <span className="ml-auto flex flex-wrap gap-2">
        {at === undefined ? (
          <Button
            aria-label={sharedPartPageText("includeIn", { role: title })}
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
            size="sm"
            variant="outline"
          >
            {sharedPartPageText("include")}
          </Button>
        ) : null}
        {at !== undefined && optional ? (
          <>
            <Button
              aria-label={sharedPartPageText("forkFor", { role: title })}
              disabled={busy}
              onClick={() =>
                onStart(
                  { change: { op: "fork", role: role.role }, on: "part", part: part.id },
                  () => forkWords(part.title, title),
                )
              }
              size="sm"
              variant="outline"
            >
              {sharedPartPageText("fork")}
            </Button>
            <Button
              aria-label={sharedPartPageText("excludeFrom", { role: title })}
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
              size="sm"
              variant="ghost"
            >
              {sharedPartPageText("exclude")}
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
          <Badge variant="outline">{sharedPartPageText("shared")}</Badge>
          <span className="text-muted-foreground text-xs tabular-nums">
            {generated ? sharedPartPageText("generated") : partFacts(part)}
          </span>
        </div>
        <p className="text-muted-foreground text-xs tabular-nums">
          {sharedPartPageText("usedByLine", {
            counts: countsText(part, 0),
            n: readers.roles.length,
            sessions: sessionsWord(readers.sessions),
          })}
        </p>
      </div>
      <section aria-label={sharedPartPageText("rolesReading")} className="flex flex-col gap-1.5">
        <h4 className={PART_HEADING}>{sharedPartPageText("usedBy")}</h4>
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
      <section aria-label={sharedPartPageText("itsText")} className="flex flex-col gap-1.5">
        <h4 className={PART_HEADING}>{sharedPartPageText("text")}</h4>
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
            {sharedPartPageText("deletePart")}
          </Button>
          <p className="text-muted-foreground text-xs">{sharedPartPageText("deletePartNote")}</p>
        </div>
      ) : null}
      {removal.problem}
      {flow.dialog}
      {removal.dialog}
    </section>
  );
}
