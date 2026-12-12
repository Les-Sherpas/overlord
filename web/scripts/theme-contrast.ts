/**
 * Prints the WCAG contrast of each built-in theme over `packages/core/src/theme/themeContrast.ts`'s pairs: per theme and
 * scheme the lowest text ratio (needs 4.5), the lowest UI ratio (needs 3) and every pair under its minimum. Run
 * `bun run scripts/theme-contrast.ts` in `web/`; the exit code is non-zero when a theme other than `blue` has a failure.
 */
import { BUILTIN_THEMES } from "@overlord/core/theme/builtins";
import { type ContrastResult, measureContrast } from "@overlord/core/theme/themeContrast";

function lowest(results: readonly ContrastResult[], minimum: number): ContrastResult | undefined {
  return results
    .filter((r) => r.minimum === minimum)
    .toSorted((a, b) => a.ratio - b.ratio)
    .at(0);
}

let failed = false;
for (const theme of BUILTIN_THEMES) {
  const results = measureContrast(theme);
  for (const scheme of ["light", "dark"] as const) {
    const own = results.filter((r) => r.scheme === scheme);
    const text = lowest(own, 4.5);
    const ui = lowest(own, 3);
    const line = (r: ContrastResult | undefined) =>
      r === undefined ? "n/a" : `${r.ratio.toFixed(2)} (${r.foreground} on ${r.background})`;
    console.log(`${theme.id} ${scheme}: ${own.length} pairs`);
    console.log(`  lowest text ratio, min 4.5: ${line(text)}`);
    console.log(`  lowest UI ratio, min 3: ${line(ui)}`);
    for (const r of own.filter((x) => !x.passes)) {
      console.log(
        `  FAIL ${r.foreground} on ${r.background}: ${r.ratio.toFixed(2)} < ${r.minimum}`,
      );
      failed ||= theme.id !== "blue";
    }
  }
}
process.exit(failed ? 1 : 0);
