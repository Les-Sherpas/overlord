import type { ReactNode } from "react";

/**
 * The toolbar's two widths, read off its own container: from `@3xl` (768px of toolbar) every control is drawn in
 * full; under it every control is an icon in the header icon button's bordered box and muted tone (`HeaderIconButton`), each a 44px target on touch, and search is one of them until it
 * opens. On touch a folded icon is drawn 36px wide and its target widened to 44px by an invisible band of 4px each
 * side; a margin of 3px each side, with the bar's 2px gap, keeps two neighbours 44px apart, so neither band covers the
 * other's, and the icons and a page title still fit a 320px phone. The band starts inside the button's 1px
 * border, so it reaches 5px past the padding edge. A page's own tools use it too, so they fold the same way.
 */
export const COMPACT_ICON =
  "relative @max-3xl/toolbar:text-muted-foreground @max-3xl/toolbar:hover:text-foreground @max-3xl/toolbar:aria-expanded:text-foreground @max-3xl/toolbar:size-header-control @max-3xl/toolbar:gap-0 @max-3xl/toolbar:px-0 pointer-coarse:@max-3xl/toolbar:mx-[3px] pointer-coarse:@max-3xl/toolbar:w-9 pointer-coarse:@max-3xl/toolbar:after:absolute pointer-coarse:@max-3xl/toolbar:after:-inset-x-[5px] pointer-coarse:@max-3xl/toolbar:after:inset-y-0";

/**
 * A page tool that can step aside: drawn as a header button (the label from `@3xl`, an icon under it) where the toolbar
 * has room, and, on a phone, an item at the top of the View menu, so the icons the title shares the header line with
 * stay few. Give the ones a phone owner needs less often (Mark seen) as `secondaryTools`; the page's one primary
 * action stays in `tools`.
 */
export type SecondaryTool = {
  readonly id: string;
  readonly label: string;
  /** Its icon, drawn beside the label in the menu and alone on a compact bar. */
  readonly icon: ReactNode;
  readonly onSelect: () => void;
};

/** Hidden on a compact toolbar while its search is open: the field takes the whole row. */
export const BESIDE_SEARCH = "@max-3xl/toolbar:group-data-[search=open]/bar:hidden";
