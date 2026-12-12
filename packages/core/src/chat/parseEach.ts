import { z } from "zod";

/**
 * The items of a list the agent passes through untyped that fit `schema`. Any that do not are logged with their count and
 * the first one's issues, so a change in the agent's shape shows in the console instead of as a silently shorter list.
 */
export function parseEach<T>(items: readonly unknown[], schema: z.ZodType<T>, what: string): T[] {
  const fit: T[] = [];
  let misfits = 0;
  let first: z.ZodError | undefined;
  for (const item of items) {
    const parsed = schema.safeParse(item);
    if (parsed.success) {
      fit.push(parsed.data);
    } else {
      misfits += 1;
      first ??= parsed.error;
    }
  }
  if (first !== undefined) {
    console.error(
      `${misfits} of ${items.length} ${what} do not fit and are not shown: ${z.prettifyError(first)}`,
    );
  }
  return fit;
}
