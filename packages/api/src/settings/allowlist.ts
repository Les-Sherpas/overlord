import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { allowlistQuery } from "./query";

/** The scout sources an allowlist row picks chats from (`SettingControl`'s `allowlist`). */
export type AllowlistSource = "whatsapp" | "imessage" | "slack";

/** An allowlist's chats as the source lists them; read again each time `landed` counts another write. */
export function useAllowlist(source: AllowlistSource, landed: number) {
  const queryClient = useQueryClient();
  const chats = useQuery(allowlistQuery({ path: { source } }));
  useEffect(() => {
    if (landed > 0) {
      void queryClient.invalidateQueries({
        queryKey: allowlistQuery({ path: { source } }).queryKey,
      });
    }
  }, [landed, queryClient, source]);
  return chats;
}
