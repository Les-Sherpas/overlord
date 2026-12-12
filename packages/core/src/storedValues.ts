/** A stored JSON list of strings, from its raw stored text; null when absent or unreadable. */
export function parseStoredList(raw: string | null): string[] | null {
  try {
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((x) => typeof x === "string") : null;
  } catch {
    return null;
  }
}

/**
 * A stored JSON record of numbers (a table's column widths, by column id), from its raw stored text; `{}` when absent
 * or unreadable.
 */
export function parseStoredSizes(raw: string | null): Readonly<Record<string, number>> {
  try {
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    return typeof parsed === "object" && parsed !== null && !Array.isArray(parsed)
      ? Object.fromEntries(
          Object.entries(parsed).filter(
            (e): e is [string, number] => typeof e[1] === "number" && Number.isFinite(e[1]),
          ),
        )
      : {};
  } catch {
    return {};
  }
}
