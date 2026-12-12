import { AuthRefused } from "@overlord/api/auth";

/**
 * Whether the request never got an answer: the device is offline, or the Mac (asleep, off its network, overlordd
 * stopped behind no proxy) did not take the connection. An answer of any status is not this.
 */
export function isUnreachable(thrown: unknown): boolean {
  return (thrown instanceof AuthRefused && thrown.status === 0) || thrown instanceof TypeError;
}
