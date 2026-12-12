import type { QueryClient } from "@tanstack/react-query";
import { enrollmentQuery } from "../auth";

/** A passkey exists now: the cached enrollment answer says so, so the sign-in page no longer offers the first one. */
export function markEnrolled(queryClient: QueryClient): void {
  queryClient.setQueryData(enrollmentQuery.queryKey, { open: false });
}

/** Ask overlordd again whether it waits for its first passkey (a failed save may still have saved one). */
export function recheckEnrollment(queryClient: QueryClient): Promise<void> {
  return queryClient.invalidateQueries({ queryKey: enrollmentQuery.queryKey });
}
