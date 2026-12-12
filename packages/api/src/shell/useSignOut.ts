import { useQueryClient } from "@tanstack/react-query";
import { dropSession } from "../auth";
import { postApiAuthLogout } from "../client/sdk.gen";

/** Ends the owner's session on overlordd and drops everything the client holds of it; rejects when overlordd refuses. */
export function useSignOut(): () => Promise<void> {
  const queryClient = useQueryClient();
  return async () => {
    await postApiAuthLogout({ throwOnError: true });
    dropSession(queryClient);
  };
}
