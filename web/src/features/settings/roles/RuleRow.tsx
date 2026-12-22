import type { ExampleV1, PartV1, RulePlaceV1, RuleV1 } from "@overlord/api/client/types.gen";
import type { PartEdit } from "@overlord/api/prompts/roles";
import {
  draftPlace,
  examplesText,
  firstLine,
  originText,
  pickedPlace,
  placeKey,
  type RuleEditDraft,
  ruleBase,
  ruleEdit,
  ruleMoved,
} from "@overlord/core/prompts/roles";
import { cn } from "cn";
import { type ReactNode, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Switch } from "@/components/atoms/Switch";
import { Callout } from "@/components/molecules/Callout";
import { RuleHistory } from "./PartHistory";
import { DraftMoved, type Readers, SharedPanel, useDraftField, useField } from "./partFields";
import { RuleFields } from "./RuleFields";

type RuleRowDraft = RuleEditDraft & {
  /** Null if unchanged, the exact base if only appended to it, or ambiguous after a removal. */
  readonly exampleShape: RuleEditDraft["base"] | "ambiguous" | null;
  /** An explicit pick of the current position may undo a move that has not settled yet. */
  readonly returnedTo: RulePlaceV1 | null;
};

function sameTrimmedExamples(a: readonly ExampleV1[], b: readonly ExampleV1[]): boolean {
  return (
    a.length === b.length &&
    a.every((example, i) => {
      const other = b[i];
      return other?.kind === example.kind && other.text.trim() === example.text.trim();
    })
  );
}

/** Persisted rows still align when the only shape change was appending blanks that saves omit. */
function hasAlignedExamples(draft: RuleRowDraft, length: number): boolean {
  return (
    (draft.exampleShape === null || draft.exampleShape === draft.base) &&
    draft.examples.length >= length &&
    draft.examples.every(({ text }, i) => (text.trim() === "") === i >= length)
  );
}

function reconcileReopenedExamples(
  current: RuleRowDraft,
  submitted: RuleRowDraft,
  acknowledged: readonly ExampleV1[],
): { readonly examples: readonly ExampleV1[]; readonly conflicted: boolean } {
  const { examples: beforeExamples } = current.base;
  if (
    sameTrimmedExamples(current.examples, beforeExamples) ||
    sameTrimmedExamples(current.examples, acknowledged)
  ) {
    return { conflicted: false, examples: acknowledged };
  }
  const length = beforeExamples.length;
  if (
    acknowledged.length !== length ||
    !hasAlignedExamples(current, length) ||
    !hasAlignedExamples(submitted, length)
  ) {
    return { conflicted: true, examples: current.examples };
  }

  let conflicted = false;
  let merged: ExampleV1[] | undefined;
  for (const [i, before] of beforeExamples.entries()) {
    const example = current.examples[i];
    const after = acknowledged[i];
    if (example?.kind !== before.kind || after?.kind !== before.kind) {
      return { conflicted: true, examples: current.examples };
    }
    const localText = example.text.trim();
    const beforeText = before.text.trim();
    const afterText = after.text.trim();
    if (localText === beforeText || localText === afterText) {
      if (example.text !== after.text) {
        merged ??= current.examples.slice();
        merged[i] = after;
      }
    } else if (afterText !== beforeText) {
      conflicted = true;
    }
  }
  return { conflicted, examples: merged ?? current.examples };
}

/**
 * A rule Overlord writes (the peers text): its id, where it comes from and its text, never edited. An edit saved over
 * it before it was generated still reads as edited, with "Use the shipped rule" to drop it.
 */
export function GeneratedRuleRow({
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
  const field = useField({ part, project, readers });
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
            size="dense"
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
export function RuleRow({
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
  const {
    draft,
    editor: field,
    setDraft,
  } = useDraftField<RuleRowDraft>({
    field: `rule:${rule.id}`,
    part,
    project,
    readers,
    rebase: (current, submitted, written, change) => {
      if (
        change.on !== "part" ||
        change.change.op !== "editRule" ||
        current.base.revision >= written.revision ||
        current.base.origin !== submitted.base.origin ||
        ruleMoved(submitted.base, current.base)
      ) {
        return current;
      }
      // Same-editor edits can intentionally undo what was submitted. A reopened editor
      // instead edited the old rule: preserve its changes without restoring untouched values.
      const reopened = current.base !== submitted.base;
      const acknowledgedExamples = change.change.examples ?? current.base.examples;
      const { examples, conflicted: examplesConflicted } =
        reopened && change.change.examples !== undefined
          ? reconcileReopenedExamples(current, submitted, acknowledgedExamples)
          : { conflicted: false, examples: current.examples };
      const text = change.change.text ?? current.base.template;
      const keepText = !reopened || current.text.trim() !== current.base.template.trim();
      const textConflicted =
        reopened && keepText && change.change.text !== undefined && current.text.trim() !== text;
      const writtenPlace = change.change.place;
      const picked = current.place ?? current.returnedTo;
      const place =
        writtenPlace === undefined
          ? current.place === submitted.place
            ? null
            : current.place
          : picked === null || placeKey(picked) === placeKey(writtenPlace)
            ? null
            : picked;
      // Keep a conflicted field's old base so DraftMoved still requires an explicit decision.
      const base = {
        ...current.base,
        examples: examplesConflicted ? current.base.examples : acknowledgedExamples,
        revision: written.revision,
        template: textConflicted ? current.base.template : text,
      };
      let exampleShape = current.exampleShape;
      if (
        examples === acknowledgedExamples ||
        (change.change.examples !== undefined &&
          current.examples === submitted.examples &&
          current.examples.length === acknowledgedExamples.length)
      ) {
        exampleShape = null;
      } else if (exampleShape === current.base && !examplesConflicted) {
        const previousLength = current.base.examples.length;
        if (
          reopened ||
          base.examples === current.base.examples ||
          (acknowledgedExamples.length === previousLength &&
            hasAlignedExamples(submitted, previousLength))
        ) {
          exampleShape = base;
        }
      }
      return {
        ...current,
        base,
        examples,
        exampleShape,
        place,
        returnedTo: null,
        text: keepText ? current.text : text,
      };
    },
  });
  // The switch saves on its own: an open draft of the text stays open across it.
  const toggle = useField({ part, project, readers });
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
              size="dense"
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
                  exampleShape: null,
                  examples: rule.examples,
                  place: null,
                  returnedTo: null,
                  text: rule.template,
                })
              }
              size="dense"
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
  readonly draft: RuleRowDraft;
  readonly setDraft: (draft: RuleRowDraft | null) => void;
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
        onPlace={(picked) => {
          const place = pickedPlace(rule, picked);
          setDraft({ ...draft, place, returnedTo: place === null ? picked : null });
        }}
        rule={rule}
        rules={rules}
        setDraft={({ examples, place, text }, reshape) =>
          setDraft({
            ...draft,
            exampleShape:
              reshape === "remove"
                ? "ambiguous"
                : reshape === "append"
                  ? (draft.exampleShape ?? draft.base)
                  : draft.exampleShape,
            examples,
            place,
            text,
          })
        }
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
