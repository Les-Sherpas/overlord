/** `one` for exactly one, else `many`: the form of a counted word that is not in the vocabulary. */
export function plural(count: number, one: string, many: string): string {
  return count === 1 ? one : many;
}
