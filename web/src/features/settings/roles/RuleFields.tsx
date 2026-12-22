import type { ExampleKindV1, RulePlaceV1, RuleV1 } from "@overlord/api/client/types.gen";
import { placeKey, placeOptions, type RuleDraft } from "@overlord/core/prompts/roles";
import { cn } from "cn";
import { useId } from "react";
import { Button } from "@/components/atoms/Button";
import { Textarea } from "@/components/atoms/Textarea";
import { NATIVE_SELECT } from "@/lib/nativeSelect";
import { FIELD } from "./partFields";

const KIND_LABEL: Readonly<Record<ExampleKindV1, string>> = {
  fail: "Fail: the rule broken",
  pass: "Pass: the rule followed",
};

/** A rule's text, examples and place as typed: the editor of a rule and of a new one. */
export function RuleFields({
  label,
  rule,
  rules,
  draft,
  onPlace,
  setDraft,
  describedBy,
}: {
  readonly label: string;
  /** The rule edited; null for a new one. */
  readonly rule: RuleV1 | null;
  /** Every rule of the part, in reading order: where this one can be read after. */
  readonly rules: readonly RuleV1[];
  readonly draft: RuleDraft;
  readonly onPlace: (place: RulePlaceV1) => void;
  readonly setDraft: (d: RuleDraft, reshape?: "append" | "remove") => void;
  readonly describedBy: string | undefined;
}) {
  const placeId = useId();
  const places = placeOptions(rule, rules);
  const setExample = (i: number, text: string) =>
    setDraft({ ...draft, examples: draft.examples.map((e, j) => (j === i ? { ...e, text } : e)) });
  const add = (kind: ExampleKindV1) =>
    setDraft({ ...draft, examples: [...draft.examples, { kind, text: "" }] }, "append");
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
              onPlace(picked.place);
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
                setDraft({ ...draft, examples: draft.examples.filter((_, j) => j !== i) }, "remove")
              }
              size="dense"
              variant="ghost"
            >
              Remove
            </Button>
          </div>
        ))}
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => add("pass")} size="dense" variant="outline">
            Add a pass example
          </Button>
          <Button onClick={() => add("fail")} size="dense" variant="outline">
            Add a fail example
          </Button>
        </div>
      </fieldset>
    </div>
  );
}
