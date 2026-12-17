import type { TableTicket } from "@overlord/api/client/types.gen";
import { storedSaidText } from "../i18n/said";

/** The kind of the ticket alert the supervisor keeps while a working session shows nothing for it
 * (`crates/overlord/src/supervisor/stagnation.rs`: a hung run, a retry loop, no progress). */
const STAGNANT = "stagnant";

/** Why a ticket reads stalled, in a few words, or null while it does not. */
export function stalledReason(s: TableTicket): string | null {
  const detail = s.alerts?.find((a) => a.kind === STAGNANT)?.detail;
  return detail === undefined ? null : storedSaidText(detail);
}
