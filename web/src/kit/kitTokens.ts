/**
 * The design-system tokens a sandboxed frame declares beside the colours its host sets per scheme, read from
 * `tokens.css`'s text: plugin frames get them in `plugin.css` (`scripts/plugin-kit.ts`), lens frames inline
 * (`features/lenses/lensKit.ts`). Pure, so the build script and the web app share it.
 */

/** The `:root` tokens that do not change with the scheme and that a frame takes as they are. */
const SCHEME_FREE = ["radius", "type-scale", "motion-fast", "motion-duration", "motion-slow"];

/** The body of `tokens.css`'s top-level `opener {` block. */
function block(css: string, opener: string): string {
  const start = css.indexOf(`\n${opener} {`);
  if (start === -1) {
    throw new Error(`web/src/tokens.css has no \`${opener} {\` block`);
  }
  return css.slice(start, css.indexOf("\n}", start + 1));
}

/**
 * The tokens a frame declares in `plugin.css`, beside the colours its bridge sets per scheme: the fonts, the text scale
 * with its line heights, the spacing unit, the radii, the easings (the `@theme inline` block less the utility layer's
 * `--color-*`, `--shadow-*` and `--spacing-*` aliases), and the scheme-free `:root` values. `--ui-text-scale` comes from
 * the bridge's theme.
 */
export function kitTokensCss(tokens: string): string {
  const declarations = (body: string) =>
    [...body.matchAll(/^\s*--([\w-]+):\s*([^;]+);/gmu)].map(
      ([, name = "", value = ""]) => [name, value] as const,
    );
  const theme = declarations(block(tokens, "@theme inline")).filter(
    ([name]) => !/^(color|shadow|spacing)-/u.test(name),
  );
  const root = declarations(block(tokens, ":root")).filter(([name]) => SCHEME_FREE.includes(name));
  return `:root {\n${[...theme, ...root].map(([name, value]) => `  --${name}: ${value};`).join("\n")}\n}\n`;
}
