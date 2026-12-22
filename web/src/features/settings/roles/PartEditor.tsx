/**
 * One part opened in place, in a role's stack or on a shared part's page: a ruled part's header, its rules and its
 * footer, a prose part's body. Every field saves through the one flow (`usePromptSave`): preview, then write under the
 * preview's confirm, a shared part's edit through the confirm that names the roles and sessions it reaches. While a
 * shared part's field holds unsaved text, a panel above its Save says who saving changes it for, and offers a fork for
 * the role it is opened in. A part Overlord writes (the peers part) is read-only. Unsaved text lives in the section's
 * drafts (`useDraft`), so it survives a role switch, with the text it was typed over: a draft whose text was saved
 * since, elsewhere, is not saved over it until its author has read the new text and reapplied the edit.
 */
import type { PartV1, RuleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { usePart, useRevisions } from "@overlord/api/prompts/roles";
import { useDraft } from "@overlord/core/prompts/drafts";
import { rulesWithHistory } from "@overlord/core/prompts/history";
import { newRule, pickedPlace, type RuleDraft, ruleIdProblem } from "@overlord/core/prompts/roles";
import { isGeneratedPart } from "@overlord/core/prompts/sharedParts";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { BlockField } from "./BlockField";
import { PartHistoryBar } from "./PartHistory";
import { type Readers, SharedPanel, useField } from "./partFields";
import { RuleFields } from "./RuleFields";
import { GeneratedRuleRow, RuleRow } from "./RuleRow";

export type { Readers } from "./partFields";

/** A rule being added, as typed: its id and its draft. */
type NewRuleDraft = { readonly id: string; readonly draft: RuleDraft };

function useNewRule(part: PartV1["part"], project: string, readers: Readers) {
  // The draft can be reopened in another editor before its write settles. The lock travels with it.
  const [held, setHeld, updateHeld] = useDraft<{
    readonly form: NewRuleDraft;
    readonly savingPart: string | null;
  }>(part.id, "newRule");
  const form = held?.form ?? null;
  const setSavingPart = (savingPart: string | null) =>
    updateHeld((current) =>
      current?.form === form ? { form: current.form, savingPart } : current,
    );
  const field = useField({
    onSaved: () => updateHeld((current) => (current?.form === form ? null : current)),
    part,
    project,
    readers,
    run: (save) => {
      setSavingPart(part.id);
      void save().finally(() => setSavingPart(null));
    },
  });
  return {
    field,
    form,
    saving: held?.savingPart === part.id,
    setForm: (next: NewRuleDraft | null) =>
      setHeld(next === null ? null : { form: next, savingPart: null }),
  };
}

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
  const { field, form: typed, saving, setForm: setTyped } = useNewRule(part, project, readers);
  const idField = useId();
  if (typed === null) {
    return (
      <li className="px-4 py-2">
        <Button
          onClick={() => setTyped({ draft: { examples: [], place: null, text: "" }, id: "" })}
          size="dense"
          variant="ghost"
        >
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
    <li className="px-4 py-3">
      <fieldset className="flex min-w-0 flex-col gap-2" disabled={saving}>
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
          onPlace={(place) =>
            setTyped({ ...typed, draft: { ...draft, place: pickedPlace(null, place) } })
          }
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
            disabled={idProblem !== null || draft.text.trim() === ""}
            onClick={() => field.save(newRule(id, draft))}
          >
            Add the rule
          </Button>
        </div>
      </fieldset>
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
