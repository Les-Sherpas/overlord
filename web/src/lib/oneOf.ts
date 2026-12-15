/**
 * Whether `value`, what a toggle group, select or tab list hands back, is one of `values`: narrows it to their union in
 * place of an unchecked cast.
 */
export function isOneOf<T extends string>(values: readonly T[], value: unknown): value is T {
  return typeof value === "string" && (values as readonly string[]).includes(value);
}
