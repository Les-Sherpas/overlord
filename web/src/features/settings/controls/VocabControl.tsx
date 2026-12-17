import type { ControlProps } from "@overlord/core/settings/control";
import { useVocabField } from "@overlord/core/settings/vocabField";
import { useId } from "react";
import { Button } from "@/components/ui/button";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { controlsText } from "./controls.i18n";

/**
 * A term as its two words, one and several, rather than the stored `one|many`. A plural not stored (the word and an
 * `s`) starts empty, its derived form as the placeholder, so it follows the word as it is edited; a plural emptied or
 * typed as the word and an `s` is stored as the word alone; both emptied give the default back. Enter or Save writes
 * it, Revert puts back the stored words. The fields start again from the stored words when they change.
 */
export function VocabControl({ row, write, reset, disabled, describedBy }: ControlProps) {
  const field = useVocabField({ reset, row, write });
  const { blank, dirty, many, one } = field;
  const id = useId();
  const oneId = `${id}-one`;
  const manyId = `${id}-many`;
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={(e) => {
        e.preventDefault();
        field.submit();
      }}
    >
      {/* The two words side by side, each field naming its word inside its border, together one control wide. */}
      <div className="grid grid-cols-2 gap-2">
        <InputGroup>
          <InputGroupAddon>
            <label className="text-muted-foreground text-xs" htmlFor={oneId}>
              {controlsText("one")}
            </label>
          </InputGroupAddon>
          <InputGroupInput
            aria-describedby={describedBy}
            aria-label={controlsText("namedOne", { name: row.label })}
            autoCapitalize="off"
            autoCorrect="off"
            disabled={disabled}
            id={oneId}
            onChange={(e) => field.setOne(e.target.value)}
            spellCheck={false}
            value={one}
          />
        </InputGroup>
        <InputGroup>
          <InputGroupAddon>
            <label className="text-muted-foreground text-xs" htmlFor={manyId}>
              {controlsText("several")}
            </label>
          </InputGroupAddon>
          <InputGroupInput
            aria-label={controlsText("namedSeveral", { name: row.label })}
            autoCapitalize="off"
            autoCorrect="off"
            disabled={disabled}
            id={manyId}
            onChange={(e) => field.setMany(e.target.value)}
            placeholder={blank ? undefined : `${one.trim()}s`}
            spellCheck={false}
            value={many}
          />
        </InputGroup>
      </div>
      {dirty ? (
        <div className="flex gap-2">
          <Button disabled={disabled || field.unsavable} size="sm" type="submit">
            {controlsText("save")}
          </Button>
          <Button
            disabled={disabled}
            onClick={field.revert}
            size="sm"
            type="button"
            variant="ghost"
          >
            {controlsText("revert")}
          </Button>
        </div>
      ) : null}
    </form>
  );
}
