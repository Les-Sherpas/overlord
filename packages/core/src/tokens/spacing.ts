import type { TokenGroup } from "./declaration";

/** The spacing unit every padding, margin, gap and size is a multiple of (`p-3` is `calc(var(--spacing) * 3)`). */
export const spacingUnit = "0.25rem";

/** The base corner radius; `radiusScale` derives the rest from it. */
export const baseRadius = "0.25rem";

/** The theme's radii: size name -> multiple of the base radius (1 is the base itself). */
export const radiusScale: Readonly<Record<string, number>> = {
  xs: 0.25,
  sm: 0.5,
  md: 0.75,
  lg: 1,
  xl: 1.5,
  "2xl": 1.75,
  "3xl": 2.25,
  "4xl": 2.75,
};

/**
 * One outer height, border included, for every control in a header bar (page header, panel and dialog headers, the
 * toolbars in them): 32px, a finger's 44px on a touch screen.
 */
export const headerControlHeight = { coarse: "2.75rem", fine: "2rem" } as const;

/**
 * The rail's one rhythm (DESIGN.md, Navigation): an item `railItemHeight` tall in both modes — the label row expanded,
 * the icon square folded — its contents inset by `railInset`, every two items that meet `railGap` apart (across a group
 * boundary as inside one, and the head and the first item, the last item and the rail's foot), and a group's label a
 * `railLabelHeight` separator band, closed to nothing folded. A finger
 * gets a 44px item: every item grows together, never only the ones that carry a count.
 */
export const railItemHeight = { coarse: "2.75rem", fine: "2rem" } as const;
export const railGap = "0.25rem";
export const railInset = "0.5rem";
export const railLabelHeight = "1.5rem";

export const spacingBase: TokenGroup = {
  values: { radius: baseRadius },
};
