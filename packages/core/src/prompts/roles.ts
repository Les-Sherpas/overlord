/**
 * Settings → Roles as text, with no state and no drawing: what a part's row says of its rules and readers, what a rule's
 * row says of its origin and examples, what a save reaches, and which settings rows belong to which role.
 */
import type {
  BlastRadiusV1,
  ExampleV1,
  GeneratedLayerV1,
  IncludeV1,
  PartSummaryV1,
  ProblemV1,
  Profile,
  RoleV1,
  RulePlaceV1,
  RuleV1,
  SettingRow,
} from "@overlord/api/client/types.gen";
import type { PartEdit } from "@overlord/api/prompts/roles";
import { NO_VOCAB } from "@overlord/api/vocab";
import { accessRowOf, accessWords, browserRowOf } from "../settings/access";
import { OVERRIDES_PART, type Shown } from "../settings/rows";
import { capitalise } from "../text";
import { word } from "../vocab";
import { rolesText } from "./roles.i18n";

/** A role's name as the list and the headings show it: the workspace's word for it, capitalised. */
export function roleName(role: Pick<RoleV1, "word">): string {
  return capitalise(role.word);
}

/** Each role's title by its profile, for the sentences that name roles. */
export function roleNames(roles: readonly RoleV1[]): Readonly<Partial<Record<Profile, string>>> {
  return Object.fromEntries(roles.map((r) => [r.role, roleName(r)]));
}

/** `roles` named in reading order: `Main session · Session · Reviewer`. */
export function namedRoles(
  roles: readonly Profile[],
  titles: Readonly<Partial<Record<Profile, string>>>,
): string {
  return roles.map((r) => titles[r] ?? r).join(" · ");
}

/**
 * What a part holds, for its row in a stack: `16 rules · 4 yours · 1 off`, `prose · 11 lines`; `off here` counts the
 * rules this role switches off of it.
 */
export function countsText(part: PartSummaryV1, offHere: number): string {
  if (part.kind === "prose") {
    return rolesText("prose", { n: part.lines });
  }
  const { total, workspace, off, generated } = part.counts;
  if (total === 0) {
    return rolesText("noRules");
  }
  return [
    rolesText("rules", { n: total }),
    workspace > 0 ? rolesText("yoursCount", { n: workspace }) : "",
    off > 0 ? rolesText("offCount", { n: off }) : "",
    offHere > 0 ? rolesText("offHere", { n: offHere }) : "",
    generated > 0 ? rolesText("generatedCount", { n: generated }) : "",
  ]
    .filter((s) => s !== "")
    .join(" · ");
}

/** A part of a role's stack the workspace has; a `missing` one names a part it no longer has. */
export type PresentInclude = Extract<IncludeV1, { readonly state: "present" }>;

/** Who reads a part, in words beside its `shared` badge: `used by 6 roles`, or `this role` for a role's own part. */
export function readersText(include: Pick<PresentInclude, "scope" | "usedBy">): string {
  return include.scope === "shared"
    ? rolesText("usedBy", { n: include.usedBy })
    : rolesText("thisRole");
}

/** Where a rule's text comes from: written by Overlord, shipped, shipped and edited here, or the workspace's own. */
export function originText(rule: Pick<RuleV1, "origin" | "edited" | "generated">): string {
  if (rule.generated !== null) {
    return rolesText("originGenerated");
  }
  if (rule.origin === "workspace") {
    return rolesText("originYours");
  }
  return rolesText(rule.edited ? "originEdited" : "originShipped");
}

/** A rule's examples in a word or two: `pass · fail`, `pass only`, `no examples`. */
export function examplesText(examples: readonly ExampleV1[]): string {
  const pass = examples.some((e) => e.kind === "pass");
  const fail = examples.some((e) => e.kind === "fail");
  if (pass && fail) {
    return rolesText("examplesPassFail");
  }
  if (pass) {
    return rolesText("examplesPass");
  }
  return rolesText(fail ? "examplesFail" : "examplesNone");
}

/**
 * A text Overlord writes for a role, as a read-only row above its parts: its title, then where it is read and its size.
 * Null for one inside a part (the peers rule), which the part's rule list shows in its place.
 */
export function generatedRow(
  layer: GeneratedLayerV1,
): { readonly title: string; readonly meta: string } | null {
  switch (layer.what) {
    case "mcpInstructions":
      return {
        meta: rolesText("mcpMeta", { n: layer.size }),
        title: rolesText("mcpTitle"),
      };
    case "tools":
      return { meta: rolesText("toolsMeta", { n: layer.size }), title: rolesText("toolsTitle") };
    case "fixed":
      return {
        meta: rolesText("fixedMeta", { n: layer.size }),
        title: rolesText("fixedTitle"),
      };
    case "peers":
      return null;
  }
}

/** A rule's first line, for its folded row. */
export function firstLine(text: string): string {
  return text.trim().split("\n")[0] ?? "";
}

/** A problem a save refuses: every kind but a reference to a rule the stack lacks, which is a warning. */
export function refuses(problem: ProblemV1): boolean {
  return problem.kind !== "danglingRef";
}

/** A problem as a line: the role it is in, then what is wrong. */
export function problemText(
  problem: ProblemV1,
  titles: Readonly<Partial<Record<Profile, string>>>,
): string {
  return rolesText("problem", {
    detail: problem.detail,
    role: titles[problem.role] ?? problem.role,
  });
}

/** Whether an edit's preview must be confirmed before it is written: a shared part, or a warning to read. */
export function needsConfirm(blast: BlastRadiusV1, shared: boolean): boolean {
  return shared || blast.problems.length > 0;
}

/** The rule ids a save adds, changes and removes across every role it reaches, each once. */
export function ruleChanges(blast: BlastRadiusV1): {
  readonly added: readonly string[];
  readonly changed: readonly string[];
  readonly removed: readonly string[];
} {
  const all = (pick: (r: BlastRadiusV1["roles"][number]) => readonly string[]) => [
    ...new Set(blast.roles.flatMap(pick)),
  ];
  return {
    added: all((r) => r.ruleDiff.added),
    changed: all((r) => r.ruleDiff.changed),
    removed: all((r) => r.ruleDiff.removed),
  };
}

/** The sessions a save reaches, as the confirm says them: told now, at their next dispatch, at their next start. */
export function sessionsText(blast: BlastRadiusV1): string {
  const { toldNow, nextDispatch, nextStart } = blast.sessions;
  if (nextStart.length === 0) {
    return rolesText("noSession", { session: word(NO_VOCAB, "session") });
  }
  return [
    rolesText("toldNow", { n: toldNow.length }),
    rolesText("nextDispatch", { n: nextDispatch.length }),
    rolesText("nextStart", { n: nextStart.length }),
  ].join(" · ");
}

/** What a confirm asks and what its button says: the button names who the change reaches. */
export type ConfirmWords = { readonly title: string; readonly button: string };

/**
 * The confirm of an edit of part `part`'s text, which changes the prompt of `roles` roles (`BlastRadiusV1.roles`, not
 * every reader: a rule switched off where it is read changes no one's).
 */
export function editWords(part: string, roles: number): ConfirmWords {
  if (roles === 0) {
    return { button: rolesText("save"), title: rolesText("saveTitle", { part }) };
  }
  return {
    button: rolesText("changeFor", { n: roles }),
    title: rolesText("changeTitle", { n: roles, part }),
  };
}

/** The confirm of a fork of shared part `part` for role `role`: that role alone reads a copy from then on. */
export function forkWords(part: string, role: string): ConfirmWords {
  return { button: rolesText("forkFor", { role }), title: rolesText("forkTitle", { part, role }) };
}

/** The confirm of a promotion: a new shared part `part`, read by `roles` roles. */
export function promoteWords(part: string, roles: number): ConfirmWords {
  return {
    button: rolesText("shareWith", { n: roles }),
    title: rolesText("shareTitle", { n: roles, part }),
  };
}

/** The confirm of a deletion of part `part`, read by `roles` roles. */
export function deleteWords(part: string, roles: number): ConfirmWords {
  return {
    button: roles === 0 ? rolesText("deletePart") : rolesText("deleteFor", { n: roles }),
    title: rolesText("deleteTitle", { part }),
  };
}

/** The confirm of role `role` starting (`include`) or stopping to read part `part`. */
export function includeWords(part: string, role: string, include: boolean): ConfirmWords {
  return include
    ? { button: rolesText("includeIn", { role }), title: rolesText("includeTitle", { part, role }) }
    : {
        button: rolesText("excludeFrom", { role }),
        title: rolesText("excludeTitle", { part, role }),
      };
}

/** A role's tabs beside its prompt: its access (settings rows) and its model (`roleModel`, no row). */
export type RoleView = "access" | "model";

const PROFILES: readonly Profile[] = [
  "lead",
  "worker",
  "documentalist",
  "reviewer",
  "orchestrator",
];

/** The role and the tab a Roles row belongs to: `sessions.mcp.worker` is the worker's access. Null for another row. */
export function roleOfSetting(
  id: string,
): { readonly role: Profile; readonly view: RoleView } | null {
  const at = accessRowOf({ id }) ?? browserRowOf({ id });
  const role = PROFILES.find((p) => p === at?.role);
  return role === undefined ? null : { role, view: "access" };
}

/**
 * The access rows of `role` among the Roles section's rows, in the order they come, each labelled by what it lists; the
 * role's server-browser switch comes last.
 */
export function roleSettings(rows: readonly SettingRow[], role: Profile): readonly Shown[] {
  const access: Shown[] = [];
  for (const row of rows) {
    const at = accessRowOf(row);
    if (at !== null && at.role === role) {
      access.push({ label: accessWords(at.kind).title, row });
    }
  }
  for (const row of rows) {
    if (browserRowOf(row)?.role === role) {
      access.push({ label: rolesText("serverBrowser"), row });
    }
  }
  return access;
}

/**
 * The Roles section's overrides of a part of the roles' stacks that the parser refuses, carried over from before parts.
 * The shipped part runs in its place; the row stays until the override is fixed or reverted, drawn above the roles
 * since a shared part belongs to several.
 */
export function roleOverridesToFix(rows: readonly SettingRow[]): Shown[] {
  return rows.filter((row) => row.part === OVERRIDES_PART).map((row) => ({ row }));
}

/**
 * A rule as the editor holds it while typed: its text, its examples, and the place picked for it in its part. `place`
 * is null until a place other than the rule's own is picked: the rule then stays where the part reads it at the save
 * (a new rule goes last), so a draft carried to another part (a fork's copy, whose rules are placed anew) never moves
 * its rule by itself.
 */
export type RuleDraft = {
  readonly text: string;
  readonly examples: readonly ExampleV1[];
  readonly place: RulePlaceV1 | null;
};

/**
 * What a rule read when its editor opened, and the part's revision then: its save is refused once the rule reads
 * otherwise, since writing the draft would put back the text it was typed over.
 */
export type RuleBase = Pick<RuleV1, "template" | "examples" | "origin"> & {
  readonly revision: number;
};

/** A draft of an existing rule: what is typed, over what. */
export type RuleEditDraft = RuleDraft & { readonly base: RuleBase };

/** Rule `rule` of a part at `revision`, as the base of a draft. */
export function ruleBase(rule: RuleV1, revision: number): RuleBase {
  return { examples: rule.examples, origin: rule.origin, revision, template: rule.template };
}

/**
 * Whether `rule` no longer reads as its draft's base: its text or examples were saved since the draft opened, in
 * another tab or by another editor. Its place and switch are not compared: the draft writes them only when changed.
 */
export function ruleMoved(base: RuleBase, rule: Pick<RuleV1, "template" | "examples">): boolean {
  return rule.template !== base.template || !sameExamples(rule.examples, base.examples);
}

/** A header, footer or prose text as typed, over the template its editor opened on at the part's `revision`. */
export type BlockDraft = {
  readonly text: string;
  readonly base: { readonly template: string; readonly revision: number };
};

/** The place a pick stores: null when it is where `rule` is read already (a new rule: last), so it stays portable. */
export function pickedPlace(
  rule: Pick<RuleV1, "place"> | null,
  picked: RulePlaceV1,
): RulePlaceV1 | null {
  return placeKey(picked) === placeKey(rule?.place ?? { at: "shipped" }) ? null : picked;
}

/**
 * The place `draft` names for `rule`. "Where it ships" picked on a shipped rule names no place once the draft is
 * carried to a fork's copy, where the rule is the workspace's own and `shipped` means last: the rule stays where the
 * copy reads it, which is where the source read it.
 */
export function draftPlace(draft: RuleEditDraft, rule: Pick<RuleV1, "origin">): RulePlaceV1 | null {
  return draft.place?.at === "shipped" && draft.base.origin === "repo" && rule.origin !== "repo"
    ? null
    : draft.place;
}

/** A place as one value of the place picker: `shipped`, `first`, `after:<rule>`. */
export function placeKey(place: RulePlaceV1): string {
  return place.at === "after" ? `after:${place.rule}` : place.at;
}

/** One choice of where a part reads a rule. */
export type PlaceOption = {
  readonly key: string;
  readonly label: string;
  readonly place: RulePlaceV1;
};

/**
 * Where a part can read rule `rule` (null: a new rule): its default place (a shipped rule's place in the shipped part,
 * last before the footer for the workspace's own), first, or right after any other rule of `rules`, in reading order.
 */
export function placeOptions(
  rule: Pick<RuleV1, "id" | "origin"> | null,
  rules: readonly Pick<RuleV1, "id">[],
): readonly PlaceOption[] {
  const shipped: RulePlaceV1 = { at: "shipped" };
  return [
    {
      key: "shipped",
      label: rolesText(rule?.origin === "repo" ? "whereItShips" : "lastBeforeFooter"),
      place: shipped,
    },
    { key: "first", label: rolesText("firstInPart"), place: { at: "first" } },
    ...rules
      .filter((r) => r.id !== rule?.id)
      .map((r): PlaceOption => {
        const place: RulePlaceV1 = { at: "after", rule: r.id };
        return { key: placeKey(place), label: rolesText("after", { id: r.id }), place };
      }),
  ];
}

function sameExamples(a: readonly ExampleV1[], b: readonly ExampleV1[]): boolean {
  return a.length === b.length && a.every((e, i) => e.kind === b[i]?.kind && e.text === b[i]?.text);
}

/** The examples a draft keeps: those with text, trimmed. */
function keptExamples(examples: readonly ExampleV1[]): ExampleV1[] {
  return examples.map((e) => ({ kind: e.kind, text: e.text.trim() })).filter((e) => e.text !== "");
}

/** The patch a draft makes to `rule`: only what differs; null when nothing does. */
export function ruleEdit(rule: RuleV1, draft: RuleEditDraft): PartEdit | null {
  const text = draft.text.trim();
  const examples = keptExamples(draft.examples);
  const place = draftPlace(draft, rule);
  const patch = {
    ...(text === rule.template.trim() ? {} : { text }),
    ...(sameExamples(examples, rule.examples) ? {} : { examples }),
    ...(place === null || placeKey(place) === placeKey(rule.place) ? {} : { place }),
  };
  return Object.keys(patch).length === 0 ? null : { op: "editRule", rule: rule.id, ...patch };
}

/** A new rule from its id and draft: at the draft's place, last before the footer unless it names another. */
export function newRule(id: string, draft: RuleDraft): PartEdit {
  return {
    examples: keptExamples(draft.examples),
    id: id.trim(),
    op: "addRule",
    text: draft.text.trim(),
    ...(draft.place === null || draft.place.at === "shipped" ? {} : { place: draft.place }),
  };
}

/**
 * Why a new rule's id cannot be saved yet: none given, or one the part already has. Its form (lowercase words joined
 * by dashes) is the daemon's check, said by the preview's refusal.
 */
export function ruleIdProblem(id: string, taken: readonly string[]): string | null {
  const t = id.trim();
  if (t === "") {
    return rolesText("ruleIdMissing");
  }
  return taken.includes(t) ? rolesText("ruleIdTaken", { id: t }) : null;
}
