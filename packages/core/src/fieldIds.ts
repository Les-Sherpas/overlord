import { useId } from "react";

/** `ids` joined for `aria-describedby`, undefined when there are none. */
export function describedBy(...ids: readonly (string | undefined | false)[]): string | undefined {
  const joined = ids.filter((v) => typeof v === "string" && v !== "").join(" ");
  return joined === "" ? undefined : joined;
}

/**
 * A control's id and the ids of its hint and its error, with the `aria-describedby` naming the ones that are drawn.
 */
export function useFieldIds(drawn: { readonly hint: boolean; readonly error: boolean }): {
  readonly id: string;
  readonly hintId: string;
  readonly errorId: string;
  readonly describedBy: string | undefined;
} {
  const id = useId();
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  return {
    describedBy: describedBy(drawn.hint && hintId, drawn.error && errorId),
    errorId,
    hintId,
    id,
  };
}
