/**
 * One part opened in place, in a role's stack or on a shared part's page: a ruled part's header, its rules and its
 * footer, a prose part's body. Every field saves through the one flow (`usePromptSave`): preview, then write under the
 * preview's confirm, a shared part's edit through the confirm that names the roles and sessions it reaches. While a
 * shared part's field holds unsaved text, a panel above its Save says who saving changes it for, and offers a fork for
 * the role it is opened in. A part Overlord writes (the peers part) is read-only. Unsaved text lives in the section's
 * drafts (`useDraft`), so it survives a role switch, with the text it was typed over: a draft whose text was saved
 * since, elsewhere, is not saved over it until its author has read the new text and reapplied the edit.
 */
import type {
  BlockNameV1,
  BlockV1,
  ExampleKindV1,
  PartV1,
  Profile,
  RuleV1,
} from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { type PartEdit, usePart, useRevisions } from "@overlord/api/prompts/roles";
import { useDraft } from "@overlord/core/prompts/drafts";
import { rulesWithHistory } from "@overlord/core/prompts/history";
import { usePromptSave } from "@overlord/core/prompts/promptSave";
import {
  type BlockDraft,
  draftPlace,
  editWords,
  examplesText,
  firstLine,
  namedRoles,
  newRule,
  originText,
  pickedPlace,
  placeKey,
  placeOptions,
  problemText,
  type RuleDraft,
  type RuleEditDraft,
  ruleBase,
  ruleEdit,
  ruleIdProblem,
  ruleMoved,
} from "@overlord/core/prompts/roles";
import { isGeneratedPart } from "@overlord/core/prompts/sharedParts";
import { cn } from "cn";
import { type ReactNode, useId, useState } from "react";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NATIVE_SELECT } from "@/components/ui/native-select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { ConfirmChange } from "./ConfirmChange";
import { PartHistoryBar, RuleHistory } from "./PartHistory";
import { sessionsWord } from "./sessionsWord";

/** Who a part's save reaches, as its editor says it before the save: the roles reading it and their sessions. */
export type Readers = {
  readonly shared: boolean;
  readonly roles: readonly Profile[];
  readonly sessions: number;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
  /** The role the part is opened in and its fork of the part, when one can take a copy of its own; null otherwise. */
  readonly fork: { readonly role: Profile; readonly start: () => void } | null;
};

const FIELD = "field-sizing-content min-h-20 max-h-[50dvh] font-mono text-xs leading-relaxed";

/**
 * The panel a shared part's editor keeps above Save while its text is unsaved: the roles and sessions saving changes it
 * for, and, opened in a role, the fork that changes it for that role alone.
 */
function SharedPanel({ readers }: { readonly readers: Readers }) {
  if (!readers.shared) {
    return null;
  }
  const n = readers.roles.length;
  const role =
    readers.fork === null ? null : (readers.titles[readers.fork.role] ?? readers.fork.role);
  return (
    <section
      aria-label="This part is shared"
      className="flex flex-col gap-1.5 rounded-md border bg-muted/40 px-3 py-2"
    >
      <p className="text-pretty text-xs">
        This part is shared: saving changes it for {n === 1 ? "1 role" : `${n} roles`} (
        {namedRoles(readers.roles, readers.titles)}) and their {sessionsWord(readers.sessions)}. You
        confirm who it reaches before it is saved.
      </p>
      {readers.fork === null || role === null ? null : (
        <p className="flex flex-wrap items-center gap-x-2 text-muted-foreground text-xs">
          Change it only for {role} instead?
          <Button onClick={readers.fork.start} size="xs" variant="outline">
            Fork for {role}
          </Button>
        </p>
      )}
    </section>
  );
}

/**
 * Said over a draft whose text was saved since it was opened (another tab, another editor): the text now, and the two
 * ways on. Saving stays off until one is taken, since the draft would put back the text it was typed over.
 */
function DraftMoved({
  current,
  onReapply,
  onDrop,
}: {
  readonly current: string;
  readonly onReapply: () => void;
  readonly onDrop: () => void;
}) {
  return (
    <Callout className="max-w-none" title="Changed since you opened it" tone="fault">
      <p>
        This text was saved elsewhere (another tab, or someone else) since you started editing it,
        and saving yours would replace it. It reads now:
      </p>
      <pre className="my-1.5 max-h-48 overflow-auto whitespace-pre-wrap rounded-md border bg-muted p-2 font-mono text-foreground text-xs leading-relaxed">
        {current.trim() === "" ? "(empty)" : current.trim()}
      </pre>
      <div className="flex flex-wrap gap-2">
        <Button onClick={onReapply} size="sm" variant="outline">
          Reapply my edit
        </Button>
        <Button onClick={onDrop} size="sm" variant="ghost">
          Drop my edit
        </Button>
      </div>
    </Callout>
  );
}

/** One field's save: its flow, its refusal said at the field, and the confirm it opens. */
function useField({
  project,
  part,
  readers,
  onSaved,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly readers: Readers;
  readonly onSaved: () => void;
}) {
  const flow = usePromptSave({ confirmed: readers.shared, onSaved, project });
  const errorId = useId();
  const said = [
    ...flow.refused.map((p) => problemText(p, readers.titles)),
    ...(flow.error === null ? [] : [flow.error]),
  ];
  const problem =
    said.length === 0 ? null : (
      <Callout className="max-w-none" id={errorId} title="Not saved" tone="fault">
        {said.length === 1 ? (
          said[0]
        ) : (
          <ul className="flex flex-col gap-1">
            {said.map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ul>
        )}
      </Callout>
    );
  const dialog = (
    <ConfirmChange
      busy={flow.busy}
      onCancel={flow.cancel}
      onConfirm={(note) => void flow.confirm(note)}
      pending={flow.pending}
      titles={readers.titles}
      words={(p) => editWords(part.title, p.blast.roles.length)}
    />
  );
  const save = (edit: PartEdit) => void flow.save({ change: edit, on: "part", part: part.id });
  /** Saves a draft over the part as overlordd reads it now; `edit` answers null when the draft's base moved. */
  const saveDraft = (edit: (now: PartV1) => PartEdit | null) => void flow.saveDraft(part.id, edit);
  return {
    dialog,
    errorId: said.length === 0 ? undefined : errorId,
    flow,
    problem,
    save,
    saveDraft,
  };
}

const BLOCK_LABEL: Readonly<Record<BlockNameV1, string>> = {
  body: "Text",
  footer: "Footer",
  header: "Header",
};

/**
 * A header, a footer or a prose part's body: its text folded to a few lines, Edit, and its editor in place; text only
 * in a part Overlord writes.
 */
function BlockField({
  project,
  part,
  name,
  block,
  readers,
  readOnly,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly name: BlockNameV1;
  readonly block: BlockV1;
  readonly readers: Readers;
  readonly readOnly: boolean;
}) {
  const [typed, setTyped] = useDraft<BlockDraft>(part.id, `block:${name}`);
  const field = useField({ onSaved: () => setTyped(null), part, project, readers });
  const moved = typed !== null && typed.base.template !== block.template;
  const over = { revision: part.revision, template: block.template };
  const label = BLOCK_LABEL[name];
  const shipped = block.repoTemplate;
  if (readOnly && block.template.trim() === "") {
    return null;
  }
  return (
    <div className="flex flex-col gap-2 px-4 py-3">
      <div className="flex items-baseline gap-2">
        <span className="font-medium text-sm">{label}</span>
        {block.edited ? <span className="text-2xs text-muted-foreground">edited</span> : null}
        {typed === null && !readOnly ? (
          <Button
            aria-label={`Edit the ${label.toLowerCase()} of ${part.title}`}
            className="ml-auto"
            onClick={() => setTyped({ base: over, text: block.template })}
            size="sm"
            variant="outline"
          >
            Edit
          </Button>
        ) : null}
      </div>
      {block.baseMoved ? (
        <Callout className="max-w-none" title="The shipped text changed" tone="note">
          This {label.toLowerCase()} was edited here before the shipped text changed under it.
          Compare them, then save again or use the shipped text.
        </Callout>
      ) : null}
      {typed === null ? (
        block.template.trim() === "" ? (
          <p className="text-muted-foreground text-xs">Empty</p>
        ) : (
          <p className="line-clamp-3 whitespace-pre-wrap font-mono text-muted-foreground text-xs leading-relaxed">
            {block.template.trim()}
          </p>
        )
      ) : (
        <>
          <Textarea
            aria-describedby={field.errorId}
            aria-label={`${part.title}: ${label.toLowerCase()}`}
            className={FIELD}
            onChange={(e) => setTyped({ ...typed, text: e.target.value })}
            spellCheck={false}
            value={typed.text}
          />
          {moved ? (
            <DraftMoved
              current={block.template}
              onDrop={() => setTyped(null)}
              onReapply={() => setTyped({ ...typed, base: over })}
            />
          ) : null}
          {field.problem}
          {typed.text === block.template ? null : <SharedPanel readers={readers} />}
          <div className="flex flex-wrap items-center gap-2">
            {block.edited && shipped !== null ? (
              <Button
                disabled={field.flow.busy}
                onClick={() => field.save({ block: name, op: "resetBlock" })}
                variant="ghost"
              >
                Use the shipped text
              </Button>
            ) : null}
            <Button className="ml-auto" onClick={() => setTyped(null)} variant="outline">
              Cancel
            </Button>
            <Button
              disabled={field.flow.busy || moved || typed.text === block.template}
              onClick={() =>
                field.saveDraft((now) =>
                  now[name]?.template === typed.base.template
                    ? { block: name, op: "setBlock", text: typed.text }
                    : null,
                )
              }
            >
              Save
            </Button>
          </div>
        </>
      )}
      {field.dialog}
    </div>
  );
}

const KIND_LABEL: Readonly<Record<ExampleKindV1, string>> = {
  fail: "Fail: the rule broken",
  pass: "Pass: the rule followed",
};

/** A rule's text, examples and place as typed: the editor of a rule and of a new one. */
function RuleFields({
  label,
  rule,
  rules,
  draft,
  setDraft,
  describedBy,
}: {
  readonly label: string;
  /** The rule edited; null for a new one. */
  readonly rule: RuleV1 | null;
  /** Every rule of the part, in reading order: where this one can be read after. */
  readonly rules: readonly RuleV1[];
  readonly draft: RuleDraft;
  readonly setDraft: (d: RuleDraft) => void;
  readonly describedBy: string | undefined;
}) {
  const placeId = useId();
  const places = placeOptions(rule, rules);
  const setExample = (i: number, text: string) =>
    setDraft({ ...draft, examples: draft.examples.map((e, j) => (j === i ? { ...e, text } : e)) });
  const add = (kind: ExampleKindV1) =>
    setDraft({ ...draft, examples: [...draft.examples, { kind, text: "" }] });
  return (
    <div className="flex flex-col gap-2">
      <Textarea
        aria-describedby={describedBy}
        aria-label={`${label}: text`}
        className={FIELD}
        onChange={(e) => setDraft({ ...draft, text: e.target.value })}
        spellCheck={false}
        value={draft.text}
      />
      <div className="flex flex-col gap-1 text-xs">
        <label className="text-muted-foreground" htmlFor={placeId}>
          Read in the part
        </label>
        <select
          className={cn(NATIVE_SELECT, "max-w-xs")}
          id={placeId}
          onChange={(e) => {
            const picked = places.find((p) => p.key === e.target.value);
            if (picked !== undefined) {
              setDraft({ ...draft, place: pickedPlace(rule, picked.place) });
            }
          }}
          value={placeKey(draft.place ?? rule?.place ?? { at: "shipped" })}
        >
          {places.map((p) => (
            <option key={p.key} value={p.key}>
              {p.label}
            </option>
          ))}
        </select>
      </div>
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1 text-muted-foreground text-xs">
          Examples, optional: one pass and one fail are recommended.
        </legend>
        {draft.examples.map((example, i) => (
          // An example has no id of its own: its place in the list is its identity while it is typed.
          // biome-ignore lint/suspicious/noArrayIndexKey: see above
          <div className="flex items-start gap-2" key={i}>
            <div className="flex min-w-0 flex-1 flex-col gap-1 text-xs">
              <span aria-hidden="true" className="text-muted-foreground">
                {KIND_LABEL[example.kind]}
              </span>
              <Textarea
                aria-label={KIND_LABEL[example.kind]}
                className="field-sizing-content min-h-10 font-mono text-xs"
                onChange={(e) => setExample(i, e.target.value)}
                spellCheck={false}
                value={example.text}
              />
            </div>
            <Button
              aria-label={`Remove the ${example.kind} example ${i + 1}`}
              className="mt-5"
              onClick={() =>
                setDraft({ ...draft, examples: draft.examples.filter((_, j) => j !== i) })
              }
              size="sm"
              variant="ghost"
            >
              Remove
            </Button>
          </div>
        ))}
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => add("pass")} size="sm" variant="outline">
            Add a pass example
          </Button>
          <Button onClick={() => add("fail")} size="sm" variant="outline">
            Add a fail example
          </Button>
        </div>
      </fieldset>
    </div>
  );
}

/**
 * A rule Overlord writes (the peers text): its id, where it comes from and its text, never edited. An edit saved over
 * it before it was generated still reads as edited, with "Use the shipped rule" to drop it.
 */
function GeneratedRuleRow({
  project,
  part,
  rule,
  readers,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly rule: RuleV1;
  readonly readers: Readers;
}) {
  const field = useField({ onSaved: () => undefined, part, project, readers });
  const legacy = rule.origin === "repo" && rule.edited;
  const meta = [originText(rule), legacy ? "edited before Overlord wrote it" : ""].filter(
    (s) => s !== "",
  );
  return (
    <li className="flex flex-col gap-1 px-4 py-3" data-rule={rule.id}>
      <span className="flex flex-wrap items-baseline gap-x-2 pl-11">
        <span className="font-mono text-sm">{rule.id}</span>
        <span className="text-2xs text-muted-foreground">{meta.join(" · ")}</span>
        {legacy ? (
          <Button
            className="ml-auto"
            disabled={field.flow.busy}
            onClick={() => field.save({ op: "deleteRule", rule: rule.id })}
            size="sm"
            variant="ghost"
          >
            Use the shipped rule
          </Button>
        ) : null}
      </span>
      <p className="line-clamp-3 whitespace-pre-wrap pl-11 font-mono text-muted-foreground text-xs leading-relaxed">
        {(rule.text ?? rule.template).trim()}
      </p>
      {field.problem}
      {field.dialog}
    </li>
  );
}

/**
 * One rule: its switch, id, where it comes from, its examples and its first line, with Edit, and History when a save
 * changed it; open, its editor. A shipped rule is switched off, never deleted; an edited one can take the shipped text
 * back; the workspace's own can be deleted.
 */
function RuleRow({
  project,
  part,
  rule,
  rules,
  offHere,
  changed,
  readers,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly rule: RuleV1;
  readonly rules: readonly RuleV1[];
  readonly offHere: boolean;
  /** A save of the part changed this rule: it has a history to open. */
  readonly changed: boolean;
  readonly readers: Readers;
}) {
  const [draft, setDraft] = useDraft<RuleEditDraft>(part.id, `rule:${rule.id}`);
  const field = useField({ onSaved: () => setDraft(null), part, project, readers });
  // The switch saves on its own: an open draft of the text stays open across it.
  const toggle = useField({ onSaved: () => undefined, part, project, readers });
  const [history, setHistory] = useState(false);
  const meta = [
    originText(rule),
    examplesText(rule.examples),
    rule.active ? "" : "off",
    offHere ? "off for this role" : "",
    rule.when === "userUnnamed" ? "only while the user has no name" : "",
  ].filter((s) => s !== "");
  return (
    <li className="flex flex-col gap-2 px-4 py-3" data-rule={rule.id}>
      <div className="flex items-start gap-3">
        <Switch
          aria-label={`Rule ${rule.id} on`}
          checked={rule.active}
          className="mt-0.5"
          disabled={toggle.flow.busy || field.flow.busy}
          onCheckedChange={(on) => toggle.save({ active: on, op: "editRule", rule: rule.id })}
        />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="flex flex-wrap items-baseline gap-x-2">
            <span className={cn("font-mono text-sm", !rule.active && "text-muted-foreground")}>
              {rule.id}
            </span>
            <span className="text-2xs text-muted-foreground">{meta.join(" · ")}</span>
          </span>
          {draft === null ? (
            <span className="truncate text-muted-foreground text-xs">
              {firstLine(rule.template)}
            </span>
          ) : null}
        </div>
        <div className="flex shrink-0 gap-1">
          {changed ? (
            <Button
              aria-expanded={history}
              aria-label={`Rule ${rule.id} history`}
              onClick={() => setHistory(!history)}
              size="sm"
              variant="ghost"
            >
              History
            </Button>
          ) : null}
          {draft === null ? (
            <Button
              aria-label={`Edit rule ${rule.id}`}
              onClick={() =>
                setDraft({
                  base: ruleBase(rule, part.revision),
                  examples: rule.examples,
                  place: null,
                  text: rule.template,
                })
              }
              size="sm"
              variant="outline"
            >
              Edit
            </Button>
          ) : null}
        </div>
      </div>
      {history ? (
        <RuleHistory part={part} project={project} rule={rule} titles={readers.titles} />
      ) : null}
      {rule.baseMoved ? (
        <Callout className="max-w-none" title="The shipped text changed" tone="note">
          This rule was edited here before its shipped text changed. Compare them, then save again
          or use the shipped text.
        </Callout>
      ) : null}
      {toggle.problem}
      {draft === null ? (
        field.problem
      ) : (
        <RuleEditor
          draft={draft}
          field={field}
          part={part}
          readers={readers}
          rule={rule}
          rules={rules}
          setDraft={setDraft}
        />
      )}
      {field.dialog}
      {toggle.dialog}
    </li>
  );
}

/** What a rule's editor takes of its `useField`: the refusal said at the field, and the saves. */
type RuleField = {
  readonly errorId: string | undefined;
  readonly flow: { readonly busy: boolean };
  readonly problem: ReactNode;
  readonly save: (edit: PartEdit) => void;
  readonly saveDraft: (edit: (now: PartV1) => PartEdit | null) => void;
};

/**
 * A rule's open editor: its fields over `draft`, the note when the rule moved under the draft, the shipped text beside
 * an edit of it, then Delete or Use the shipped rule, Cancel and Save. Its saves and refusals are `field`'s.
 */
function RuleEditor({
  draft,
  setDraft,
  field,
  part,
  readers,
  rule,
  rules,
}: {
  readonly draft: RuleEditDraft;
  readonly setDraft: (draft: RuleEditDraft | null) => void;
  readonly field: RuleField;
  readonly part: PartV1["part"];
  readonly readers: Readers;
  readonly rule: RuleV1;
  readonly rules: readonly RuleV1[];
}) {
  const moved = ruleMoved(draft.base, rule);
  const edit = moved ? null : ruleEdit(rule, draft);
  return (
    <>
      <RuleFields
        describedBy={field.errorId}
        draft={{ ...draft, place: draftPlace(draft, rule) }}
        label={`Rule ${rule.id}`}
        rule={rule}
        rules={rules}
        setDraft={(d) => setDraft({ ...d, base: draft.base })}
      />
      {moved ? (
        <DraftMoved
          current={rule.template}
          onDrop={() => setDraft(null)}
          onReapply={() => setDraft({ ...draft, base: ruleBase(rule, part.revision) })}
        />
      ) : null}
      {rule.repoTemplate !== null && rule.repoTemplate !== draft.text ? (
        <details className="text-xs">
          <summary className="cursor-pointer text-muted-foreground">The shipped text</summary>
          <pre className="mt-1 whitespace-pre-wrap rounded-md border bg-muted p-2 font-mono leading-relaxed">
            {rule.repoTemplate}
          </pre>
        </details>
      ) : null}
      {field.problem}
      {edit === null ? null : <SharedPanel readers={readers} />}
      <div className="flex flex-wrap items-center gap-2">
        {rule.origin === "workspace" ? (
          <Button
            disabled={field.flow.busy}
            onClick={() => field.save({ op: "deleteRule", rule: rule.id })}
            variant="ghost"
          >
            Delete the rule
          </Button>
        ) : null}
        {rule.origin === "repo" && rule.edited ? (
          <Button
            disabled={field.flow.busy}
            onClick={() => field.save({ op: "deleteRule", rule: rule.id })}
            variant="ghost"
          >
            Use the shipped rule
          </Button>
        ) : null}
        <Button className="ml-auto" onClick={() => setDraft(null)} variant="outline">
          Cancel
        </Button>
        <Button
          disabled={field.flow.busy || edit === null || draft.text.trim() === ""}
          onClick={() =>
            field.saveDraft((now) => {
              const fresh = now.rules.find((r) => r.id === rule.id);
              return fresh === undefined || ruleMoved(draft.base, fresh)
                ? null
                : ruleEdit(fresh, draft);
            })
          }
        >
          Save
        </Button>
      </div>
    </>
  );
}

/** A rule being added, as typed: its id and its draft. */
type NewRuleDraft = { readonly id: string; readonly draft: RuleDraft };

const EMPTY: NewRuleDraft = { draft: { examples: [], place: null, text: "" }, id: "" };

/** Add rule: a button, then the new rule's id, text, examples and place; last in the part unless placed elsewhere. */
function NewRule({
  project,
  part,
  rules,
  readers,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly rules: readonly RuleV1[];
  readonly readers: Readers;
}) {
  const [typed, setTyped] = useDraft<NewRuleDraft>(part.id, "newRule");
  const idField = useId();
  const field = useField({ onSaved: () => setTyped(null), part, project, readers });
  if (typed === null) {
    return (
      <li className="px-4 py-2">
        <Button onClick={() => setTyped(EMPTY)} size="sm" variant="ghost">
          Add a rule
        </Button>
      </li>
    );
  }
  const { id, draft } = typed;
  const idProblem = ruleIdProblem(
    id,
    rules.map((r) => r.id),
  );
  const touched = id !== "";
  return (
    <li className="flex flex-col gap-2 px-4 py-3">
      <div className="flex flex-col gap-1 text-xs">
        <label className="text-muted-foreground" htmlFor={idField}>
          Id: lowercase words joined by dashes, as other rules and notices name it
        </label>
        <Input
          aria-describedby={touched && idProblem !== null ? `${idField}-problem` : undefined}
          aria-invalid={touched && idProblem !== null}
          className="max-w-xs font-mono"
          id={idField}
          onChange={(e) => setTyped({ ...typed, id: e.target.value })}
          value={id}
        />
        {touched && idProblem !== null ? (
          <span className="text-muted-foreground" id={`${idField}-problem`}>
            {idProblem}
          </span>
        ) : null}
      </div>
      <RuleFields
        describedBy={field.errorId}
        draft={draft}
        label="New rule"
        rule={null}
        rules={rules}
        setDraft={(d) => setTyped({ ...typed, draft: d })}
      />
      {field.problem}
      {draft.text === "" ? null : <SharedPanel readers={readers} />}
      <div className="flex flex-wrap items-center gap-2">
        <Button className="ml-auto" onClick={() => setTyped(null)} variant="outline">
          Cancel
        </Button>
        <Button
          disabled={field.flow.busy || idProblem !== null || draft.text.trim() === ""}
          onClick={() => field.save(newRule(id, draft))}
        >
          Add the rule
        </Button>
      </div>
      {field.dialog}
    </li>
  );
}

/**
 * A part opened in a role's stack or on its own page: read when opened, then its fields. `off`: its rules this role
 * switches off. A part Overlord writes shows its text and rules, read-only.
 */
export function PartEditor({
  project,
  id,
  off,
  readers,
}: {
  readonly project: string;
  readonly id: string;
  readonly off: readonly string[];
  readonly readers: Readers;
}) {
  const read = usePart(project, id, true);
  // Read once the part is known to have saves: it tells which rules have a history, and the histories open on it.
  const saves = useRevisions(project, id, (read.data?.part.revision ?? 0) > 0);
  if (read.isError) {
    return (
      <p className="px-4 py-3 text-muted-foreground text-sm">Not read: {messageOf(read.error)}</p>
    );
  }
  const part = read.data;
  if (part === undefined) {
    return <p className="px-4 py-3 text-muted-foreground text-sm">Reading the part…</p>;
  }
  const summary = part.part;
  const readOnly = isGeneratedPart(summary);
  const history =
    readOnly || summary.revision === 0 ? null : (
      <PartHistoryBar part={part} project={project} titles={readers.titles} />
    );
  const changed = rulesWithHistory(saves.data?.revisions ?? []);
  if (part.body !== null) {
    return (
      <div className="flex flex-col divide-y">
        {history}
        <BlockField
          block={part.body}
          name="body"
          part={summary}
          project={project}
          readers={readers}
          readOnly={readOnly}
        />
      </div>
    );
  }
  return (
    <div className="flex flex-col divide-y">
      {history}
      {readOnly ? (
        <p className="px-4 py-3 text-muted-foreground text-xs">
          Overlord writes this part for each session: it is read here, never edited.
        </p>
      ) : null}
      {part.header === null ? null : (
        <BlockField
          block={part.header}
          name="header"
          part={summary}
          project={project}
          readers={readers}
          readOnly={readOnly}
        />
      )}
      <ul aria-label={`Rules of ${summary.title}`} className="flex flex-col divide-y">
        {part.rules.length === 0 ? (
          <li className="px-4 py-3 text-muted-foreground text-xs">No rules yet.</li>
        ) : null}
        {part.rules.map((rule) =>
          rule.generated === null ? (
            <RuleRow
              changed={changed.has(rule.id)}
              key={rule.id}
              offHere={off.includes(rule.id)}
              part={summary}
              project={project}
              readers={readers}
              rule={rule}
              rules={part.rules}
            />
          ) : (
            <GeneratedRuleRow
              key={rule.id}
              part={summary}
              project={project}
              readers={readers}
              rule={rule}
            />
          ),
        )}
        {readOnly ? null : (
          <NewRule part={summary} project={project} readers={readers} rules={part.rules} />
        )}
      </ul>
      {part.footer === null ? null : (
        <BlockField
          block={part.footer}
          name="footer"
          part={summary}
          project={project}
          readers={readers}
          readOnly={readOnly}
        />
      )}
    </div>
  );
}
