/** The `source` a published artifact's Brief pin carries, `artifact:<id>` (spec §2). */
const PIN_SOURCE = "artifact:";

/** The artifact a pin stands for; null for any other pin. */
export function artifactOfPin(pin: { readonly source: string | null }): string | null {
  return pin.source?.startsWith(PIN_SOURCE) === true ? pin.source.slice(PIN_SOURCE.length) : null;
}
