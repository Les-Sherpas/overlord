/** `value` held between `min` and `max`; with `max < min` the result is `max`. */
export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}
