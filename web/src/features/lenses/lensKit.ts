import kitSheet from "virtual:lens-kit-sheet";

/**
 * The design system a lens is drawn with: the kit's tokens (text scale, spacing, radii, fonts) and its `ov-*` classes,
 * the same ones a plugin frame loads in `plugin.css`, inlined because the lens frame's CSP loads nothing
 * (`vite-plugin-lens-kit.ts` reads them). The colours come per scheme from the theme sheet (`lensBaseSheet`). The
 * first rule orders the layers: the frame's element rules (`lens-base`) under the kit (`components`), and the lens's
 * own unlayered CSS over both.
 */
export const LENS_KIT_SHEET = `@layer lens-base, components;\n${kitSheet}`;
