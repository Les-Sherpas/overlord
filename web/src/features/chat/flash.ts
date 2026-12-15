/** A row the cited-message jump and the navigator flash: a soft tint that fades over `duration-700`. */
export const FLASH = "rounded-lg transition-colors duration-700 data-flash:bg-primary/10";

/** How long the tint holds before it fades: past `FLASH`'s fade-in, so the row is seen tinted. */
const FLASH_HOLD_MS = 1600;

/** Tint `row` (drawn with `FLASH`) a moment, so the user sees which row a jump landed on. */
export function flashRow(row: HTMLElement): void {
  row.dataset["flash"] = "";
  window.setTimeout(() => delete row.dataset["flash"], FLASH_HOLD_MS);
}
