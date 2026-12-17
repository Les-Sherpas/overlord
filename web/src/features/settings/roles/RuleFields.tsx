import type { ExampleKindV1, RuleV1 } from "@overlord/api/client/types.gen";
import { pickedPlace, placeKey, placeOptions, type RuleDraft } from "@overlord/core/prompts/roles";
import { cn } from "cn";
import { useId } from "react";
import { Button } from "@/components/ui/button";
import { NATIVE_SELECT } from "@/components/ui/native-select";
import { Textarea } from "@/components/ui/textarea";
import { FIELD } from "./partFields";
import { ruleFieldsText } from "./RuleFields.i18n";

/** A rule's text, examples and place as typed: the editor of a rule and of a new one. */
export function RuleFields({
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
        aria-label={ruleFieldsText("text", { label })}
        className={FIELD}
        onChange={(e) => setDraft({ ...draft, text: e.target.value })}
        spellCheck={false}
        value={draft.text}
      />
      <div className="flex flex-col gap-1 text-xs">
        <label className="text-muted-foreground" htmlFor={placeId}>
          {ruleFieldsText("readIn")}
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
        <legend className="mb-1 text-muted-foreground text-xs">{ruleFieldsText("examples")}</legend>
        {draft.examples.map((example, i) => (
          // An example has no id of its own: its place in the list is its identity while it is typed.
          // biome-ignore lint/suspicious/noArrayIndexKey: see above
          <div className="flex items-start gap-2" key={i}>
            <div className="flex min-w-0 flex-1 flex-col gap-1 text-xs">
              <span aria-hidden="true" className="text-muted-foreground">
                {ruleFieldsText(example.kind)}
              </span>
              <Textarea
                aria-label={ruleFieldsText(example.kind)}
                className="field-sizing-content min-h-10 font-mono text-xs"
                onChange={(e) => setExample(i, e.target.value)}
                spellCheck={false}
                value={example.text}
              />
            </div>
            <Button
              aria-label={ruleFieldsText(example.kind === "pass" ? "removePass" : "removeFail", {
                n: i + 1,
              })}
              className="mt-5"
              onClick={() =>
                setDraft({ ...draft, examples: draft.examples.filter((_, j) => j !== i) })
              }
              size="sm"
              variant="ghost"
            >
              {ruleFieldsText("remove")}
            </Button>
          </div>
        ))}
        <div className="flex flex-wrap gap-2">
          <Button onClick={() => add("pass")} size="sm" variant="outline">
            {ruleFieldsText("addPass")}
          </Button>
          <Button onClick={() => add("fail")} size="sm" variant="outline">
            {ruleFieldsText("addFail")}
          </Button>
        </div>
      </fieldset>
    </div>
  );
}
