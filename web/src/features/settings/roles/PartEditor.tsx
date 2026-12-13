/**
 * One part of a role's stack, opened in place: a ruled part's header, its rules and its footer, a prose part's body.
 * Every field saves through the one flow (`usePartSave`): preview, then write under the preview's confirm, a shared
 * part's edit through the confirm that names the roles and sessions it reaches. While a shared part's field holds
 * unsaved text, a line above its Save says who saving changes it for.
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
import { type PartEdit, usePart } from "@overlord/api/prompts/roles";
import { usePartSave } from "@overlord/core/prompts/partSave";
import {
  examplesText,
  firstLine,
  namedRoles,
  newRule,
  originText,
  problemText,
  type RuleDraft,
  ruleEdit,
  ruleIdProblem,
} from "@overlord/core/prompts/roles";
import { cn } from "cn";
import { useId, useState } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { Callout } from "../Callout";
import { ConfirmChange } from "./ConfirmChange";

/** Who a part's save reaches, as its editor says it before the save: the roles reading it and their sessions. */
export type Readers = {
  readonly shared: boolean;
  readonly roles: readonly Profile[];
  readonly sessions: number;
  readonly titles: Readonly<Partial<Record<Profile, string>>>;
};

const FIELD = "field-sizing-content min-h-20 max-h-[50dvh] font-mono text-xs leading-relaxed";

/** The line a shared part's editor keeps above Save while its text is unsaved. */
function SharedLine({ readers }: { readonly readers: Readers }) {
  if (!readers.shared) {
    return null;
  }
  const n = readers.roles.length;
  return (
    <p className="text-pretty text-muted-foreground text-xs">
      This part is shared: saving changes it for {n === 1 ? "1 role" : `${n} roles`} (
      {namedRoles(readers.roles, readers.titles)}) and their{" "}
      {readers.sessions === 1 ? "1 session" : `${readers.sessions} sessions`}. You confirm who it
      reaches before it is saved.
    </p>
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
  const flow = usePartSave({ onSaved, part: part.id, project, shared: readers.shared });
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
      partTitle={part.title}
      pending={flow.pending}
      titles={readers.titles}
    />
  );
  return { dialog, errorId: said.length === 0 ? undefined : errorId, flow, problem };
}

const BLOCK_LABEL: Readonly<Record<BlockNameV1, string>> = {
  body: "Text",
  footer: "Footer",
  header: "Header",
};

/** A header, a footer or a prose part's body: its text folded to a few lines, Edit, and its editor in place. */
function BlockField({
  project,
  part,
  name,
  block,
  readers,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly name: BlockNameV1;
  readonly block: BlockV1;
  readonly readers: Readers;
}) {
  const [typed, setTyped] = useState<string | null>(null);
  const field = useField({ onSaved: () => setTyped(null), part, project, readers });
  const label = BLOCK_LABEL[name];
  const save = (edit: PartEdit) => void field.flow.save(edit);
  const shipped = block.repoTemplate;
  return (
    <div className="flex flex-col gap-2 px-4 py-3">
      <div className="flex items-baseline gap-2">
        <span className="font-medium text-sm">{label}</span>
        {block.edited ? <span className="text-2xs text-muted-foreground">edited</span> : null}
        {typed === null ? (
          <Button
            aria-label={`Edit the ${label.toLowerCase()} of ${part.title}`}
            className="ml-auto"
            onClick={() => setTyped(block.template)}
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
            onChange={(e) => setTyped(e.target.value)}
            spellCheck={false}
            value={typed}
          />
          {field.problem}
          {typed === block.template ? null : <SharedLine readers={readers} />}
          <div className="flex flex-wrap items-center gap-2">
            {block.edited && shipped !== null ? (
              <Button
                disabled={field.flow.busy}
                onClick={() => save({ block: name, op: "resetBlock" })}
                variant="ghost"
              >
                Use the shipped text
              </Button>
            ) : null}
            <Button className="ml-auto" onClick={() => setTyped(null)} variant="outline">
              Cancel
            </Button>
            <Button
              disabled={field.flow.busy || typed === block.template}
              onClick={() => save({ block: name, op: "setBlock", text: typed })}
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

/** A rule's text and examples as typed: the editor of a rule and of a new one. */
function RuleFields({
  label,
  draft,
  setDraft,
  describedBy,
}: {
  readonly label: string;
  readonly draft: RuleDraft;
  readonly setDraft: (d: RuleDraft) => void;
  readonly describedBy: string | undefined;
}) {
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
 * One rule: its switch, id, where it comes from, its examples and its first line, with Edit; open, its editor. A
 * shipped rule is switched off, never deleted; an edited one can take the shipped text back; the workspace's own can be
 * deleted.
 */
function RuleRow({
  project,
  part,
  rule,
  offHere,
  readers,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly rule: RuleV1;
  readonly offHere: boolean;
  readonly readers: Readers;
}) {
  const [draft, setDraft] = useState<RuleDraft | null>(null);
  const field = useField({ onSaved: () => setDraft(null), part, project, readers });
  // The switch saves on its own: an open draft of the text stays open across it.
  const toggle = useField({ onSaved: () => undefined, part, project, readers });
  const save = (edit: PartEdit) => void field.flow.save(edit);
  const edit = draft === null ? null : ruleEdit(rule, draft);
  const meta = [
    originText(rule),
    examplesText(rule.examples),
    rule.active ? "" : "off",
    offHere ? "off for this role" : "",
    rule.when === "userUnnamed" ? "only while the user has no name" : "",
  ].filter((s) => s !== "");
  if (rule.generated !== null) {
    return (
      <li className="flex flex-col gap-1 px-4 py-3" data-rule={rule.id}>
        <span className="flex flex-wrap items-baseline gap-x-2 pl-11">
          <span className="font-mono text-sm">{rule.id}</span>
          <span className="text-2xs text-muted-foreground">{originText(rule)}</span>
        </span>
        <p className="line-clamp-3 whitespace-pre-wrap pl-11 font-mono text-muted-foreground text-xs leading-relaxed">
          {(rule.text ?? rule.template).trim()}
        </p>
      </li>
    );
  }
  return (
    <li className="flex flex-col gap-2 px-4 py-3" data-rule={rule.id}>
      <div className="flex items-start gap-3">
        <Switch
          aria-label={`Rule ${rule.id} on`}
          checked={rule.active}
          className="mt-0.5"
          disabled={toggle.flow.busy || field.flow.busy}
          onCheckedChange={(on) =>
            void toggle.flow.save({ active: on, op: "editRule", rule: rule.id })
          }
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
        {draft === null ? (
          <Button
            aria-label={`Edit rule ${rule.id}`}
            onClick={() => setDraft({ examples: rule.examples, text: rule.template })}
            size="sm"
            variant="outline"
          >
            Edit
          </Button>
        ) : null}
      </div>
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
        <>
          <RuleFields
            describedBy={field.errorId}
            draft={draft}
            label={`Rule ${rule.id}`}
            setDraft={setDraft}
          />
          {rule.repoTemplate !== null && rule.repoTemplate !== draft.text ? (
            <details className="text-xs">
              <summary className="cursor-pointer text-muted-foreground">The shipped text</summary>
              <pre className="mt-1 whitespace-pre-wrap rounded-md border bg-muted p-2 font-mono leading-relaxed">
                {rule.repoTemplate}
              </pre>
            </details>
          ) : null}
          {field.problem}
          {edit === null ? null : <SharedLine readers={readers} />}
          <div className="flex flex-wrap items-center gap-2">
            {rule.origin === "workspace" ? (
              <Button
                disabled={field.flow.busy}
                onClick={() => save({ op: "deleteRule", rule: rule.id })}
                variant="ghost"
              >
                Delete the rule
              </Button>
            ) : null}
            {rule.origin === "repo" && rule.edited ? (
              <Button
                disabled={field.flow.busy}
                onClick={() => save({ op: "deleteRule", rule: rule.id })}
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
              onClick={() => (edit === null ? undefined : save(edit))}
            >
              Save
            </Button>
          </div>
        </>
      )}
      {field.dialog}
      {toggle.dialog}
    </li>
  );
}

const EMPTY: RuleDraft = { examples: [], text: "" };

/** Add rule: a button, then the new rule's id, text and examples; saved last in the part, before its footer. */
function NewRule({
  project,
  part,
  taken,
  readers,
}: {
  readonly project: string;
  readonly part: PartV1["part"];
  readonly taken: readonly string[];
  readonly readers: Readers;
}) {
  const [draft, setDraft] = useState<RuleDraft | null>(null);
  const [id, setId] = useState("");
  const idField = useId();
  const field = useField({
    onSaved: () => {
      setDraft(null);
      setId("");
    },
    part,
    project,
    readers,
  });
  if (draft === null) {
    return (
      <li className="px-4 py-2">
        <Button onClick={() => setDraft(EMPTY)} size="sm" variant="ghost">
          Add a rule
        </Button>
      </li>
    );
  }
  const idProblem = ruleIdProblem(id, taken);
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
          onChange={(e) => setId(e.target.value)}
          value={id}
        />
        {touched && idProblem !== null ? (
          <span className="text-muted-foreground" id={`${idField}-problem`}>
            {idProblem}
          </span>
        ) : null}
      </div>
      <RuleFields describedBy={field.errorId} draft={draft} label="New rule" setDraft={setDraft} />
      {field.problem}
      {draft.text === "" ? null : <SharedLine readers={readers} />}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          className="ml-auto"
          onClick={() => {
            setDraft(null);
            setId("");
          }}
          variant="outline"
        >
          Cancel
        </Button>
        <Button
          disabled={field.flow.busy || idProblem !== null || draft.text.trim() === ""}
          onClick={() => void field.flow.save(newRule(id, draft))}
        >
          Add the rule
        </Button>
      </div>
      {field.dialog}
    </li>
  );
}

/** A part opened in a role's stack: read when opened, then its fields. `off`: its rules this role switches off. */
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
  if (part.body !== null) {
    return (
      <BlockField
        block={part.body}
        name="body"
        part={summary}
        project={project}
        readers={readers}
      />
    );
  }
  return (
    <div className="flex flex-col divide-y">
      {part.header === null ? null : (
        <BlockField
          block={part.header}
          name="header"
          part={summary}
          project={project}
          readers={readers}
        />
      )}
      <ul aria-label={`Rules of ${summary.title}`} className="flex flex-col divide-y">
        {part.rules.length === 0 ? (
          <li className="px-4 py-3 text-muted-foreground text-xs">No rules yet.</li>
        ) : null}
        {part.rules.map((rule) => (
          <RuleRow
            key={rule.id}
            offHere={off.includes(rule.id)}
            part={summary}
            project={project}
            readers={readers}
            rule={rule}
          />
        ))}
        <NewRule
          part={summary}
          project={project}
          readers={readers}
          taken={part.rules.map((r) => r.id)}
        />
      </ul>
      {part.footer === null ? null : (
        <BlockField
          block={part.footer}
          name="footer"
          part={summary}
          project={project}
          readers={readers}
        />
      )}
    </div>
  );
}
