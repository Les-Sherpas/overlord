/**
 * A control's touch target on a coarse pointer: an invisible `after` 44px tall, centred on the control's line and as
 * wide as the control, so a finger hits it while the drawing stays at its text. The control must be `relative`.
 */
const TAP_BAND_BASE =
  "pointer-coarse:after:absolute pointer-coarse:after:inset-x-0 pointer-coarse:after:top-1/2 pointer-coarse:after:h-11";

/** The 44px touch band of a control as wide as its row. */
export const TAP_BAND = `${TAP_BAND_BASE} pointer-coarse:after:-translate-y-1/2`;

/** The 44px touch band of a short control (a word, a fold), at least 44px wide as well. */
export const TAP_BAND_MIN_W = `${TAP_BAND_BASE} pointer-coarse:after:min-w-11 pointer-coarse:after:-translate-y-1/2`;
