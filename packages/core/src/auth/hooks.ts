import { meQuery, SessionGone } from "@overlord/api/auth";
import { useQuery } from "@tanstack/react-query";

/**
 * Who is signed in, for a pre-session page. A "no session" already on hand is trusted rather than refetched on
 * mount, so a page reached from another (or from a redirect) draws its signed-out card at once instead of a
 * "checking" card that is replaced a moment later.
 */
export function useSession() {
  return useQuery({
    ...meQuery,
    refetchOnMount: (query) => !(query.state.error instanceof SessionGone),
  });
}
