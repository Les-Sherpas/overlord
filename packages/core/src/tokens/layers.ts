/**
 * The layer scale: in-pane floats and sticky heads, popovers anchored in a pane and clipped to it, the shell's own
 * floats, then portaled overlays. A component's inner layers stay local inside its own stacking context.
 */
export const layers = {
  chrome: 30,
  float: 10,
  overlay: 50,
  "pane-popover": 20,
} as const;
