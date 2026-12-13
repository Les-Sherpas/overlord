/**
 * Settings → Roles: a list of the roles, then the Shared group (the Used by overview and a page per shared part),
 * beside what is picked. A role has the tabs Prompt (the parts its sessions read, in reading order, each opening in
 * place), Access (what they are allowed and not, name by name: servers, skills, verbs), Model and Final prompt (the
 * text a session of the role reads of Overlord's prompt, each piece labelled). The section's settings rows are drawn in their role's tab; a search
 * that opens one picks its role and tab first. Unsaved text is kept for the whole section, so a role switch or a move
 * to a shared part's page keeps it. A part's override the parser refuses belongs to no one role: it is drawn above the
 * roles until it is fixed or reverted.
 */
import type { GeneratedV1, PartSummaryV1, Profile, RoleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useParts, useRoles } from "@overlord/api/prompts/roles";
import { DraftsContext, useDraftStore } from "@overlord/core/prompts/drafts";
import {
  type RoleView,
  roleName,
  roleOfSetting,
  roleOverridesToFix,
  roleSettings,
} from "@overlord/core/prompts/roles";
import { isGeneratedPart } from "@overlord/core/prompts/sharedParts";
import { MainModel } from "@overlord/core/settings/control";
import type { Group, Shown } from "@overlord/core/settings/rows";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { useContext, useState } from "react";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { RoleFinalPrompt } from "@/features/prompts/RoleFinalPrompt";
import { Callout } from "../Callout";
import { PART_HEADING } from "../Row";
import { PartList } from "../SectionPane";
import { NewSharedPart } from "./PartForms";
import { RoleAccess } from "./RoleAccess";
import { RoleStack } from "./RoleStack";
import { SharedPartPage } from "./SharedPartPage";
import { UsedByMatrix } from "./UsedByMatrix";

/** A row a search opens: its id, and a count that tells two openings of the same row apart. */
export type Reveal = { readonly row: string; readonly n: number };

type View = "prompt" | "final" | RoleView;

/** What the pane shows beside its list: a role, a shared part's page, or the Used by overview. */
type Picked =
  | { readonly kind: "role"; readonly role: Profile }
  | { readonly kind: "part"; readonly part: string }
  | { readonly kind: "usedBy" };

function sessionsWord(n: number): string {
  return n === 1 ? "1 session" : `${n} sessions`;
}

const NAV_ITEM =
  "flex w-full flex-col items-start rounded-sm px-2 py-1.5 text-left text-sm outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11";
const NAV_CURRENT =
  "bg-sidebar-accent font-medium text-sidebar-accent-foreground shadow-[inset_2px_0_0_var(--primary)] hover:bg-sidebar-accent";

/** One entry of the list: its name, a fact under it, current when it is what the pane shows. */
function NavItem({
  current,
  name,
  fact,
  onPick,
}: {
  readonly current: boolean;
  readonly name: string;
  readonly fact: string;
  readonly onPick: () => void;
}) {
  return (
    <li className="shrink-0">
      <button
        aria-current={current ? "true" : undefined}
        className={cn(NAV_ITEM, current && NAV_CURRENT)}
        onClick={onPick}
        type="button"
      >
        <span>{name}</span>
        <span className="font-normal text-2xs text-muted-foreground tabular-nums">{fact}</span>
      </button>
    </li>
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
  const drafts = useDraftStore();
  const [picked, setPicked] = useState<Picked>({ kind: "role", role: "lead" });
  const [view, setView] = useState<View>("prompt");
  // The generated text "Read it" asked for, and a count that tells two asks for the same one apart. One ask scrolls
  // once: leaving the Final prompt or its role drops it, so the tab opened again by hand scrolls nowhere.
  const [reading, setReading] = useState<{ readonly what: GeneratedV1; readonly n: number } | null>(
    null,
  );
  const show = (next: View) => {
    setView(next);
    if (next !== "final") {
      setReading(null);
    }
  };
  const pickRole = (role: Profile, next: View) => {
    setPicked({ kind: "role", role });
    setView(next);
    setReading(null);
  };
  const [seen, setSeen] = useState(reveal);
  if (reveal !== seen) {
    setSeen(reveal);
    const at = reveal === null ? null : roleOfSetting(reveal.row);
    if (at !== null) {
      pickRole(at.role, at.view);
    }
  }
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
  const every = parts.data?.parts;
  if (all === undefined || every === undefined) {
    return <p className="text-muted-foreground text-sm">Reading the roles…</p>;
  }
  const shared = every.filter((p) => p.scope === "shared");
  const page = picked.kind === "part" ? shared.find((p) => p.id === picked.part) : undefined;
  // A shared part deleted since it was picked leaves its page for the overview.
  const showing: Picked =
    picked.kind === "part" && page === undefined ? { kind: "usedBy" } : picked;
  const role =
    all.find((r) => showing.kind === "role" && r.role === showing.role) ??
    (showing.kind === "role" ? all[0] : undefined);
  const overrides = roleOverridesToFix(group.parts.flatMap((p) => p.shown.map((s) => s.row)));
  return (
    <DraftsContext value={drafts}>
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
        <nav
          aria-label="Roles and shared parts"
          className="flex flex-col gap-3 md:w-48 md:shrink-0"
        >
          <div>
            <h3 className={cn(PART_HEADING, "mb-1.5")}>Roles</h3>
            <ul aria-label="Roles" className="flex gap-1 overflow-x-auto max-md:pb-1 md:flex-col">
              {all.map((r) => (
                <NavItem
                  current={role?.role === r.role}
                  fact={sessionsWord(r.liveSessions.length)}
                  key={r.role}
                  name={roleName(r)}
                  onPick={() => pickRole(r.role, view)}
                />
              ))}
            </ul>
          </div>
          <div>
            <h3 className={cn(PART_HEADING, "mb-1.5")}>Shared</h3>
            <ul
              aria-label="Shared parts"
              className="flex gap-1 overflow-x-auto max-md:pb-1 md:flex-col"
            >
              <NavItem
                current={showing.kind === "usedBy"}
                fact="every part by role"
                name="Used by"
                onPick={() => setPicked({ kind: "usedBy" })}
              />
              {shared.map((p) => (
                <NavItem
                  current={page?.id === p.id}
                  fact={
                    isGeneratedPart(p)
                      ? "generated by Overlord"
                      : `${p.usedBy.length} role${p.usedBy.length === 1 ? "" : "s"}`
                  }
                  key={p.id}
                  name={p.title}
                  onPick={() => setPicked({ kind: "part", part: p.id })}
                />
              ))}
            </ul>
            <NewSharedPart
              onMade={(id) => setPicked({ kind: "part", part: id })}
              project={project}
              roles={all}
              taken={every.map((p) => p.id)}
            />
          </div>
        </nav>
        {showing.kind === "usedBy" ? (
          <UsedByMatrix
            onPart={(id) => setPicked({ kind: "part", part: id })}
            onRole={(r) => pickRole(r, "prompt")}
            parts={every}
            roles={all}
          />
        ) : null}
        {page === undefined ? null : (
          <SharedPartPage
            key={page.id}
            onRole={(r) => pickRole(r, "prompt")}
            part={page}
            project={project}
            roles={all}
          />
        )}
        {role === undefined ? null : (
          <RolePage
            group={group}
            onFinal={(what) => {
              setView("final");
              setReading((was) => ({ n: (was?.n ?? 0) + 1, what }));
            }}
            onRole={pickRole}
            onSection={onSection}
            onSharedPage={(id) => setPicked({ kind: "part", part: id })}
            parts={every}
            project={project}
            reading={reading}
            role={role}
            roles={all}
            setView={show}
            view={view}
          />
        )}
      </div>
    </DraftsContext>
  );
}

/** A role's page: its name and sessions, then its tabs. */
function RolePage({
  group,
  project,
  role,
  roles,
  parts,
  view,
  setView,
  reading,
  onFinal,
  onRole,
  onSection,
  onSharedPage,
}: {
  readonly group: Group;
  readonly project: string;
  readonly role: RoleV1;
  readonly roles: readonly RoleV1[];
  readonly parts: readonly PartSummaryV1[];
  readonly view: View;
  readonly setView: (view: View) => void;
  readonly reading: { readonly what: GeneratedV1; readonly n: number } | null;
  readonly onFinal: (what: GeneratedV1) => void;
  readonly onRole: (role: Profile, view: View) => void;
  readonly onSection: (id: string) => void;
  readonly onSharedPage: (part: string) => void;
}) {
  const rows = roleSettings(
    group.parts.flatMap((p) => p.shown.map((s) => s.row)),
    role.role,
  );
  const title = roleName(role);
  return (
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
            // A role's stack is its own: a refusal said in one is not carried to the next role picked.
            key={role.role}
            onFinal={onFinal}
            onSharedPage={onSharedPage}
            parts={parts}
            project={project}
            role={role}
            roles={roles}
          />
        </TabsContent>
        <TabsContent className="pt-3" value="access">
          <RoleAccess onSection={onSection} project={project} role={role} rows={rows.access} />
        </TabsContent>
        <TabsContent className="pt-3" value="model">
          <RoleModel
            onRole={onRole}
            onSection={onSection}
            project={project}
            role={role}
            roles={roles}
            rows={rows.model}
          />
        </TabsContent>
        <TabsContent className="pt-3" value="final">
          {view === "final" ? (
            <RoleFinalPrompt profile={role.role} project={project} reveal={reading} />
          ) : null}
        </TabsContent>
      </Tabs>
    </section>
  );
}
