import type { TableTicket } from "@overlord/api/client/types.gen";

/** The kind of the ticket alert the supervisor keeps while a working session shows nothing for it
 * (`crates/overlord/src/supervisor/stagnation.rs`: a hung run, a retry loop, no progress). */
const STAGNANT = "stagnant";

/** Why a ticket reads stalled, in a few words, or null while it does not. */
export function stalledReason(s: TableTicket): string | null {
  return s.alerts?.find((a) => a.kind === STAGNANT)?.detail ?? null;
}
