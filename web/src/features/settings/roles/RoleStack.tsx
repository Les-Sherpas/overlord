/**
 * A role's Prompt tab: Overlord's generated texts, then its parts in reading order. Each part opens in place; a shared
 * part carries its badge, a link to its page, and the role's fork and exclude; a role's own ruled part can make rules
 * shared. Under the parts, the role can start reading another shared part.
 */
import type {
  GeneratedV1,
  PartScopeV1,
  PartSummaryV1,
  RoleV1,
} from "@overlord/api/client/types.gen";
import { DraftsContext } from "@overlord/core/prompts/drafts";
import { usePromptSave } from "@overlord/core/prompts/promptSave";
import {
  countsText,
  forkWords,
  generatedRow,
  includeWords,
  type PresentInclude,
  problemText,
  readersText,
  roleName,
  roleNames,
} from "@overlord/core/prompts/roles";
import {
  forkedText,
  isGeneratedPart,
  isOptionalShared,
  sharedPosition,
  withInclude,
  withoutInclude,
} from "@overlord/core/prompts/sharedParts";
import { MainModel } from "@overlord/core/settings/control";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { ChevronRightIcon, Trash2Icon } from "lucide-react";
import { useContext, useId, useState } from "react";
import { Callout } from "@/components/panel/Callout";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { NATIVE_SELECT } from "@/components/ui/native-select";
import { ROW_LIST } from "../Row";
import { useChangeFlow } from "./ChangeFlow";
import { ConfirmChange } from "./ConfirmChange";
import { PartEditor, type Readers } from "./PartEditor";
import { PromoteControl } from "./PartForms";
import { roleStackText } from "./RoleStack.i18n";

/** Who reads `part` and their sessions, as its editor says it before a save; `fork` the role's copy, where it has one. */
export function readersOf(
  scope: PartScopeV1,
  part: PartSummaryV1 | undefined,
  roles: readonly RoleV1[],
  fork: Readers["fork"],
): Readers {
  const reading = part?.usedBy.map((u) => u.role) ?? [];
  return {
    fork,
    roles: reading,
    sessions: roles
      .filter((r) => reading.includes(r.role))
      .reduce((n, r) => n + r.liveSessions.length, 0),
    shared: scope === "shared",
    titles: roleNames(roles),
  };
}

/** A stack row's header: its place, title, badge, readers and counts; a click opens or closes its editor. */
function StackRowToggle({
  include,
  part,
  forked,
  open,
  panel,
  onToggle,
}: {
  readonly include: PresentInclude;
  readonly part: PartSummaryV1 | undefined;
  readonly forked: string;
  readonly open: boolean;
  readonly panel: string;
  readonly onToggle: () => void;
}) {
  const shared = include.scope === "shared";
  const generated = part !== undefined && isGeneratedPart(part);
  return (
    <button
      aria-controls={open ? panel : undefined}
      aria-expanded={open}
      className="group flex min-w-0 flex-1 cursor-pointer items-start gap-3 px-4 py-3 text-left hover:bg-muted pointer-coarse:min-h-11"
      onClick={onToggle}
      type="button"
    >
      <span className="w-4 shrink-0 text-right font-mono text-muted-foreground text-xs tabular-nums leading-5">
        {include.position}
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
          <span className="font-medium text-sm">{include.title}</span>
          {shared ? <Badge variant="outline">{roleStackText("shared")}</Badge> : null}
          <span className="text-2xs text-muted-foreground">
            {generated ? roleStackText("generated") : readersText(include)}
          </span>
          {part?.edited ? (
            <span className="text-2xs text-muted-foreground">{roleStackText("edited")}</span>
          ) : null}
        </span>
        <span className="text-muted-foreground text-xs tabular-nums">
          {part === undefined ? "" : countsText(part, include.disabledRules.length)}
          {forked === "" ? "" : ` · ${forked}`}
        </span>
      </span>
      <span className="flex shrink-0 items-center gap-1 text-muted-foreground text-xs leading-5">
        {roleStackText(open ? "close" : "open")}
        <ChevronRightIcon
          aria-hidden="true"
          className={cn("size-4 transition-transform duration-150", open && "rotate-90")}
        />
      </span>
    </button>
  );
}

/** What an open row offers beside its editor: fork or exclude an optional shared part, promote an own ruled one. */
function StackRowActions({
  flow,
  fork,
  include,
  optional,
  parts,
  project,
  role,
  roles,
}: {
  readonly flow: ReturnType<typeof useChangeFlow>;
  readonly fork: () => void;
  readonly include: PresentInclude;
  readonly optional: boolean;
  readonly parts: readonly PartSummaryV1[];
  readonly project: string;
  readonly role: RoleV1;
  readonly roles: readonly RoleV1[];
}) {
  const roleTitle = roleName(role);
  return (
    <div className="flex flex-wrap items-center gap-2 px-4 pt-3">
      {optional ? (
        <>
          <Button disabled={flow.busy} onClick={fork} size="sm" variant="outline">
            {roleStackText("forkFor", { role: roleTitle })}
          </Button>
          <Button
            disabled={flow.busy}
            onClick={() =>
              flow.start(
                {
                  includes: withoutInclude(role.stack, include.part),
                  on: "stack",
                  revision: role.revision,
                  role: role.role,
                },
                () => includeWords(include.title, roleTitle, false),
              )
            }
            size="sm"
            variant="ghost"
          >
            {roleStackText("excludeFrom", { role: roleTitle })}
          </Button>
        </>
      ) : (
        <PromoteControl
          part={{ id: include.part, title: include.title }}
          project={project}
          role={role.role}
          roles={roles}
          taken={parts.map((p) => p.id)}
        />
      )}
    </div>
  );
}

/** One part in a role's stack: its place, title, badge, readers and counts, opening on its editor and its actions. */
function StackRow({
  project,
  role,
  include,
  part,
  roles,
  parts,
  onSharedPage,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly include: PresentInclude;
  readonly part: PartSummaryV1 | undefined;
  readonly roles: readonly RoleV1[];
  readonly parts: readonly PartSummaryV1[];
  readonly onSharedPage: (part: string) => void;
}) {
  const drafts = useContext(DraftsContext);
  // A part left with unsaved text opens again with it when its role is picked again.
  const [open, setOpen] = useState(() => drafts?.holds(include.part) ?? false);
  const titles = roleNames(roles);
  const roleTitle = roleName(role);
  const flow = useChangeFlow({
    onSaved: (written) => {
      // A fork's copy takes the text typed over the part it copies.
      if ("part" in written && written.part !== include.part) {
        drafts?.move(include.part, written.part);
      }
    },
    project,
    titles,
  });
  const shared = include.scope === "shared";
  const generated = part !== undefined && isGeneratedPart(part);
  const optional = part !== undefined && isOptionalShared(part);
  const fork = () =>
    flow.start({ change: { op: "fork", role: role.role }, on: "part", part: include.part }, () =>
      forkWords(include.title, roleTitle),
    );
  const forked =
    part === undefined ? "" : forkedText(part, (id) => parts.find((p) => p.id === id)?.title ?? id);
  const panel = `part-${include.part}`;
  return (
    <li className="flex flex-col" data-part={include.part}>
      <div className="flex items-start">
        <StackRowToggle
          forked={forked}
          include={include}
          onToggle={() => setOpen(!open)}
          open={open}
          panel={panel}
          part={part}
        />
        {shared ? (
          <Button
            aria-label={roleStackText("pageOf", { part: include.title })}
            className="mt-2.5 mr-2"
            onClick={() => onSharedPage(include.part)}
            size="sm"
            variant="ghost"
          >
            {roleStackText("sharedPage")}
            <ChevronRightIcon aria-hidden="true" data-icon="inline-end" />
          </Button>
        ) : null}
      </div>
      {open ? (
        <div className="flex flex-col border-t bg-background/40" id={panel}>
          {part?.baseMoved ? (
            <Callout
              className="mx-4 mt-3 max-w-none"
              title={roleStackText("shippedChanged")}
              tone="note"
            >
              {roleStackText("shippedChangedBody")}
            </Callout>
          ) : null}
          {optional || (!shared && include.kind === "ruled" && !generated) ? (
            <StackRowActions
              flow={flow}
              fork={fork}
              include={include}
              optional={optional}
              parts={parts}
              project={project}
              role={role}
              roles={roles}
            />
          ) : null}
          {flow.problem === null ? null : <div className="px-4 pt-3">{flow.problem}</div>}
          <PartEditor
            id={include.part}
            off={include.disabledRules}
            project={project}
            readers={readersOf(
              include.scope,
              part,
              roles,
              optional ? { role: role.role, start: fork } : null,
            )}
          />
        </div>
      ) : null}
      {flow.dialog}
    </li>
  );
}

/**
 * An entry of a role's stack naming a part the workspace no longer has (a shipped part a release renamed or removed):
 * its place and id, and its removal from the stack, which lets the role's prompt render again.
 */
function MissingRow({
  part,
  position,
  busy,
  onRemove,
}: {
  readonly part: string;
  readonly position: number;
  readonly busy: boolean;
  readonly onRemove: () => void;
}) {
  return (
    <li className="flex items-start gap-3 px-4 py-3" data-part={part} data-state="missing">
      <span className="w-4 shrink-0 text-right font-mono text-muted-foreground text-xs tabular-nums leading-5">
        {position}
      </span>
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="break-all font-medium font-mono text-sm">{part}</span>
        <span className="text-pretty text-muted-foreground text-xs">
          {roleStackText("missing")}
        </span>
      </span>
      <Button
        aria-label={roleStackText("removeMissing", { part })}
        className="text-destructive hover:text-destructive"
        disabled={busy}
        onClick={onRemove}
        size="icon-sm"
        variant="ghost"
      >
        <Trash2Icon aria-hidden="true" />
      </Button>
    </li>
  );
}

/** Under a role's parts: start reading a shared part it does not read yet, right before its own parts. */
function IncludeShared({
  project,
  role,
  roles,
  parts,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly roles: readonly RoleV1[];
  readonly parts: readonly PartSummaryV1[];
}) {
  const unread = parts.filter(
    (p) => p.scope === "shared" && !role.stack.some((i) => i.part === p.id),
  );
  const [picked, setPicked] = useState("");
  const flow = useChangeFlow({ onSaved: () => setPicked(""), project, titles: roleNames(roles) });
  const field = useId();
  if (unread.length === 0) {
    return null;
  }
  const part = unread.find((p) => p.id === picked);
  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-end gap-2">
        <div className="flex min-w-0 flex-col gap-1 text-xs">
          <label className="text-muted-foreground" htmlFor={field}>
            {roleStackText("readShared", { role: role.word })}
          </label>
          <select
            className={cn(NATIVE_SELECT, "w-64 max-w-full")}
            id={field}
            onChange={(e) => setPicked(e.target.value)}
            value={picked}
          >
            <option value="">{roleStackText("pickShared")}</option>
            {unread.map((p) => (
              <option key={p.id} value={p.id}>
                {p.title}
              </option>
            ))}
          </select>
        </div>
        <Button
          disabled={part === undefined || flow.busy}
          onClick={() =>
            part === undefined
              ? undefined
              : flow.start(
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
                  () => includeWords(part.title, roleName(role), true),
                )
          }
          variant="outline"
        >
          {roleStackText("include")}
        </Button>
      </div>
      {flow.problem}
      {flow.dialog}
    </div>
  );
}

/** A role's prompt: what Overlord writes for it, then its parts in the order its sessions read them, after omp's own. */
export function RoleStack({
  project,
  role,
  roles,
  parts,
  onFinal,
  onSharedPage,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly roles: readonly RoleV1[];
  readonly parts: readonly PartSummaryV1[];
  readonly onFinal: (what: GeneratedV1) => void;
  readonly onSharedPage: (part: string) => void;
}) {
  const { vocab } = useContext(MainModel);
  // Removing a missing entry reaches this role alone and drops no rule: it is written once its preview finds nothing
  // to refuse or warn of, with no confirm.
  const removal = usePromptSave({ confirmed: false, onSaved: () => undefined, project });
  const titles = roleNames(roles);
  const notRemoved = [
    ...removal.refused.map((p) => problemText(p, titles)),
    ...(removal.error === null ? [] : [removal.error]),
  ];
  const generated = role.generated.flatMap((layer) => {
    const row = generatedRow(layer);
    return row === null ? [] : [{ ...row, what: layer.what }];
  });
  return (
    <div className="flex flex-col gap-2">
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        {roleStackText("intro", { role: role.word })}
      </p>
      {role.promptError === null ? null : (
        <Callout className="max-w-none" title={roleStackText("noRender")} tone="fault">
          {role.promptError}
        </Callout>
      )}
      {role.shippedStackMoved ? (
        <Callout className="max-w-none" title={roleStackText("orderChanged")} tone="note">
          {roleStackText("orderChangedBody", { workspace: word(vocab, "workspace") })}
        </Callout>
      ) : null}
      {generated.length === 0 ? null : (
        <ul aria-label={roleStackText("textsRead", { role: role.word })} className={ROW_LIST}>
          {generated.map((g) => (
            <li className="flex items-start gap-3 px-4 py-3" data-generated={g.what} key={g.what}>
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="font-medium text-sm">{g.title}</span>
                <span className="text-2xs text-muted-foreground tabular-nums">{g.meta}</span>
              </span>
              <Button
                aria-label={roleStackText("readInFinal", { title: g.title })}
                onClick={() => onFinal(g.what)}
                size="sm"
                variant="ghost"
              >
                {roleStackText("readIt")}
              </Button>
            </li>
          ))}
        </ul>
      )}
      {notRemoved.length === 0 ? null : (
        <Callout className="max-w-none" title={roleStackText("notRemoved")} tone="fault">
          {notRemoved.join(" ")}
        </Callout>
      )}
      <ol aria-label={roleStackText("partsRead", { role: role.word })} className={ROW_LIST}>
        {role.stack.map((include) =>
          include.state === "missing" ? (
            <MissingRow
              busy={removal.busy}
              key={include.part}
              onRemove={() =>
                void removal.save({
                  includes: withoutInclude(role.stack, include.part),
                  on: "stack",
                  revision: role.revision,
                  role: role.role,
                })
              }
              part={include.part}
              position={include.position}
            />
          ) : (
            <StackRow
              include={include}
              key={include.part}
              onSharedPage={onSharedPage}
              part={parts.find((p) => p.id === include.part)}
              parts={parts}
              project={project}
              role={role}
              roles={roles}
            />
          ),
        )}
      </ol>
      <ConfirmChange
        busy={removal.busy}
        onCancel={removal.cancel}
        onConfirm={(note) => void removal.confirm(note)}
        pending={removal.pending}
        titles={titles}
        words={() => ({
          button: roleStackText("removeIt"),
          title: roleStackText("removeMissingTitle", { role: roleName(role) }),
        })}
      />
      <IncludeShared parts={parts} project={project} role={role} roles={roles} />
    </div>
  );
}
