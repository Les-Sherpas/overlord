/**
 * A native `<select>` drawn as a field: the same edge, height, focus and error states as `Input`. Its edge keeps the
 * `--field` contrast under the pointer, where `Input`'s hover border is fainter.
 */
export const NATIVE_SELECT =
  "h-8 w-full min-w-0 rounded-lg border border-field bg-card px-2 text-sm outline-none transition-colors focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:bg-muted disabled:text-subtle-foreground aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 pointer-coarse:h-11 pointer-coarse:text-base";
