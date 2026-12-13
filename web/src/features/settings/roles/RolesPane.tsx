/**
 * Settings → Roles: the roles in a list beside the role picked, its tabs Prompt (the parts its sessions read, in
 * reading order, each opening in place), Access (the MCP servers and skills they start with), Model and Final prompt
 * (the text a session of the role reads of Overlord's prompt, each piece labelled). The section's
 * settings rows are drawn in their role's tab; a search that opens one picks its role and tab first. A part's override
 * the parser refuses belongs to no one role: it is drawn above the roles until it is fixed or reverted.
 */
import type { PartSummaryV1, Profile, RoleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useParts, useRoles } from "@overlord/api/prompts/roles";
import {
  countsText,
  generatedRow,
  type PresentInclude,
  problemText,
  type RoleView,
  readersText,
  roleName,
  roleNames,
  roleOfSetting,
  roleOverridesToFix,
  roleSettings,
} from "@overlord/core/prompts/roles";
import { useStackRemove } from "@overlord/core/prompts/stackRemove";
import { MainModel } from "@overlord/core/settings/control";
import type { Group, Shown } from "@overlord/core/settings/rows";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { ChevronRightIcon, Trash2Icon } from "lucide-react";
import { useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { RoleFinalPrompt } from "@/features/prompts/RoleFinalPrompt";
import { Callout } from "../Callout";
import { RoleAccessSummary } from "../RoleAccessSummary";
import { PART_HEADING, ROW_LIST } from "../Row";
import { PartList } from "../SectionPane";
import { PartEditor, type Readers } from "./PartEditor";

/** A row a search opens: its id, and a count that tells two openings of the same row apart. */
export type Reveal = { readonly row: string; readonly n: number };

type View = "prompt" | "final" | RoleView;

function sessionsWord(n: number): string {
  return n === 1 ? "1 session" : `${n} sessions`;
}

/** Who reads `part` and their sessions, as its editor says it before a save. */
function readersOf(
  include: PresentInclude,
  part: PartSummaryV1 | undefined,
  roles: readonly RoleV1[],
): Readers {
  const reading = part?.usedBy.map((u) => u.role) ?? [];
  return {
    roles: reading,
    sessions: roles
      .filter((r) => reading.includes(r.role))
      .reduce((n, r) => n + r.liveSessions.length, 0),
    shared: include.scope === "shared",
    titles: roleNames(roles),
  };
}

/** One part in a role's stack: its place, title, readers and counts, opening on its editor. */
function StackRow({
  project,
  include,
  part,
  roles,
}: {
  readonly project: string;
  readonly include: PresentInclude;
  readonly part: PartSummaryV1 | undefined;
  readonly roles: readonly RoleV1[];
}) {
  const [open, setOpen] = useState(false);
  const panel = `part-${include.part}`;
  return (
    <li className="flex flex-col" data-part={include.part}>
      <button
        aria-controls={open ? panel : undefined}
        aria-expanded={open}
        className="group flex w-full cursor-pointer items-start gap-3 px-4 py-3 text-left hover:bg-muted pointer-coarse:min-h-11"
        onClick={() => setOpen(!open)}
        type="button"
      >
        <span className="w-4 shrink-0 text-right font-mono text-muted-foreground text-xs tabular-nums leading-5">
          {include.position}
        </span>
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className="font-medium text-sm">{include.title}</span>
            <span className="text-2xs text-muted-foreground">{readersText(include)}</span>
            {part?.edited ? (
              <span className="text-2xs text-muted-foreground">· edited here</span>
            ) : null}
          </span>
          <span className="text-muted-foreground text-xs tabular-nums">
            {part === undefined ? "" : countsText(part, include.disabledRules.length)}
          </span>
        </span>
        <span className="flex shrink-0 items-center gap-1 text-muted-foreground text-xs leading-5">
          {open ? "Close" : "Open"}
          <ChevronRightIcon
            aria-hidden="true"
            className={cn("size-4 transition-transform duration-150", open && "rotate-90")}
          />
        </span>
      </button>
      {open ? (
        <div className="border-t bg-background/40" id={panel}>
          {part?.baseMoved ? (
            <Callout className="mx-4 mt-3 max-w-none" title="The shipped text changed" tone="note">
              The shipped text of this part changed under an edit made here. The edited field says
              so below.
            </Callout>
          ) : null}
          <PartEditor
            id={include.part}
            off={include.disabledRules}
            project={project}
            readers={readersOf(include, part, roles)}
          />
        </div>
      ) : null}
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
          Missing: no part has this id any more. Remove it to render the role's prompt.
        </span>
      </span>
      <Button
        aria-label={`Remove missing part ${part} from the stack`}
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

/** A role's prompt: its parts in the order its sessions read them, after omp's own. */
function RoleStack({
  project,
  role,
  roles,
  parts,
  onFinal,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly roles: readonly RoleV1[];
  readonly parts: ReadonlyMap<string, PartSummaryV1>;
  readonly onFinal: () => void;
}) {
  const { vocab } = useContext(MainModel);
  const removal = useStackRemove({ project, role: role.role, stack: role.stack });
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
        What a {role.word} reads of Overlord's texts, top to bottom: what Overlord writes,
        read-only, then the parts. A shared part is the same text in every role that reads it:
        saving one asks you to confirm the roles and sessions it reaches.
      </p>
      {role.promptError === null ? null : (
        <Callout className="max-w-none" title="This role's prompt does not render" tone="fault">
          {role.promptError}
        </Callout>
      )}
      {role.shippedStackMoved ? (
        <Callout className="max-w-none" title="The shipped order changed" tone="note">
          This {word(vocab, "workspace")} set this role's parts before a release changed the shipped
          order.
        </Callout>
      ) : null}
      {generated.length === 0 ? null : (
        <ul aria-label={`Overlord's texts a ${role.word} reads`} className={ROW_LIST}>
          {generated.map((g) => (
            <li className="flex items-start gap-3 px-4 py-3" data-generated={g.what} key={g.what}>
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="font-medium text-sm">{g.title}</span>
                <span className="text-2xs text-muted-foreground tabular-nums">{g.meta}</span>
              </span>
              <Button
                aria-label={`Read “${g.title}” in the final prompt`}
                onClick={onFinal}
                size="sm"
                variant="ghost"
              >
                Read it
              </Button>
            </li>
          ))}
        </ul>
      )}
      {notRemoved.length === 0 ? null : (
        <Callout className="max-w-none" title="Not removed" tone="fault">
          {notRemoved.join(" ")}
        </Callout>
      )}
      <ol aria-label={`Parts a ${role.word} reads`} className={ROW_LIST}>
        {role.stack.map((include) =>
          include.state === "missing" ? (
            <MissingRow
              busy={removal.busy}
              key={include.part}
              onRemove={() => void removal.remove(include.part)}
              part={include.part}
              position={include.position}
            />
          ) : (
            <StackRow
              include={include}
              key={include.part}
              part={parts.get(include.part)}
              project={project}
              roles={roles}
            />
          ),
        )}
      </ol>
    </div>
  );
}

/** A role's model: its row, or for a role with none, what it runs on and where that is set. */
function RoleModel({
  project,
  role,
  roles,
  rows,
  onRole,
  onSection,
}: {
  readonly project: string;
  readonly role: RoleV1;
  readonly roles: readonly RoleV1[];
  readonly rows: readonly Shown[];
  readonly onRole: (role: Profile, view: View) => void;
  readonly onSection: (id: string) => void;
}) {
  const { vocab } = useContext(MainModel);
  if (rows.length > 0) {
    return <PartList project={project} quietAsk={false} shown={rows} />;
  }
  const main = roles.find((r) => r.role === "lead")?.word ?? word(vocab, "main-session");
  return (
    <div className="flex flex-col gap-2">
      <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
        A {role.word} runs on the {word(vocab, "workspace")} default, the {main}'s model, unless it
        has a model of its own under Models.
      </p>
      <div className="flex flex-wrap gap-2">
        <Button onClick={() => onRole("lead", "model")} size="sm" variant="outline">
          The {main}'s model
        </Button>
        <Button onClick={() => onSection("models")} size="sm" variant="outline">
          Models
        </Button>
      </div>
    </div>
  );
}

export function RolesPane({
  group,
  project,
  reveal,
  onSection,
}: {
  readonly group: Group;
  readonly project: string;
  readonly reveal: Reveal | null;
  readonly onSection: (id: string) => void;
}) {
  const roles = useRoles(project);
  const parts = useParts(project);
  const [picked, setPicked] = useState<Profile>("lead");
  const [view, setView] = useState<View>("prompt");
  const [seen, setSeen] = useState(reveal);
  if (reveal !== seen) {
    setSeen(reveal);
    const at = reveal === null ? null : roleOfSetting(reveal.row);
    if (at !== null) {
      setPicked(at.role);
      setView(at.view);
    }
  }
  const pick = (role: Profile, next: View) => {
    setPicked(role);
    setView(next);
  };
  if (roles.isError || parts.isError) {
    return (
      <Callout title="Roles not read" tone="fault">
        <p>{messageOf(roles.error ?? parts.error)}</p>
        <Button
          className="mt-2"
          onClick={() => {
            void roles.refetch();
            void parts.refetch();
          }}
          size="sm"
          variant="outline"
        >
          Try again
        </Button>
      </Callout>
    );
  }
  const all = roles.data?.roles;
  if (all === undefined || parts.data === undefined) {
    return <p className="text-muted-foreground text-sm">Reading the roles…</p>;
  }
  const byId = new Map(parts.data.parts.map((p) => [p.id, p]));
  const role = all.find((r) => r.role === picked) ?? all[0];
  if (role === undefined) {
    return null;
  }
  const sectionRows = group.parts.flatMap((p) => p.shown.map((s) => s.row));
  const rows = roleSettings(sectionRows, role.role);
  const overrides = roleOverridesToFix(sectionRows);
  const title = roleName(role);
  return (
    <>
      {overrides.length === 0 ? null : (
        <section aria-label="Overrides to fix" className="mb-6 flex flex-col gap-2">
          <h3 className={PART_HEADING}>Overrides to fix</h3>
          <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
            Each was written before prompts had parts and does not read as one: the shipped part
            runs in its place until you fix it or revert it.
          </p>
          <PartList project={project} quietAsk={false} shown={overrides} />
        </section>
      )}
      <div className="flex flex-col gap-4 md:flex-row md:items-start">
        <nav aria-label="Roles" className="md:w-48 md:shrink-0">
          <h3 className={cn(PART_HEADING, "mb-1.5 max-md:sr-only")}>Roles</h3>
          <ul className="flex gap-1 overflow-x-auto max-md:pb-1 md:flex-col">
            {all.map((r) => (
              <li className="shrink-0" key={r.role}>
                <button
                  aria-current={r.role === role.role ? "true" : undefined}
                  className={cn(
                    "flex w-full flex-col items-start rounded-sm px-2 py-1.5 text-left text-sm outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11",
                    r.role === role.role &&
                      "bg-sidebar-accent font-medium text-sidebar-accent-foreground shadow-[inset_2px_0_0_var(--primary)] hover:bg-sidebar-accent",
                  )}
                  onClick={() => pick(r.role, view)}
                  type="button"
                >
                  <span>{roleName(r)}</span>
                  <span className="font-normal text-2xs text-muted-foreground tabular-nums">
                    {sessionsWord(r.liveSessions.length)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </nav>
        <section aria-label={title} className="flex min-w-0 flex-1 flex-col gap-3">
          <div className="flex flex-wrap items-baseline gap-x-3">
            <h3 className="font-semibold text-base">{title}</h3>
            <span className="text-muted-foreground text-xs tabular-nums">
              {sessionsWord(role.liveSessions.length)}
              {role.liveSessions.length === 0 ? "" : `: ${role.liveSessions.join(", ")}`}
            </span>
          </div>
          <Tabs onValueChange={(v) => setView(v as View)} value={view}>
            <TabsList>
              <TabsTrigger value="prompt">Prompt</TabsTrigger>
              <TabsTrigger value="access">Access</TabsTrigger>
              <TabsTrigger value="model">Model</TabsTrigger>
              <TabsTrigger value="final">Final prompt</TabsTrigger>
            </TabsList>
            <TabsContent className="pt-3" keepMounted={true} value="prompt">
              <RoleStack
                onFinal={() => setView("final")}
                parts={byId}
                project={project}
                role={role}
                roles={all}
              />
            </TabsContent>
            <TabsContent className="flex flex-col gap-4 pt-3" value="access">
              <RoleAccessSummary project={project} rows={rows.access.map((s) => s.row)} />
              <PartList project={project} quietAsk={false} shown={rows.access} />
            </TabsContent>
            <TabsContent className="pt-3" value="model">
              <RoleModel
                onRole={pick}
                onSection={onSection}
                project={project}
                role={role}
                roles={all}
                rows={rows.model}
              />
            </TabsContent>
            <TabsContent className="pt-3" value="final">
              {view === "final" ? <RoleFinalPrompt profile={role.role} project={project} /> : null}
            </TabsContent>
          </Tabs>
        </section>
      </div>
    </>
  );
}
