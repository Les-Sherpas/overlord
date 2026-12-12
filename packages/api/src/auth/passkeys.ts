import { useQuery } from "@tanstack/react-query";
import { getApiAuthPasskeysQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiAuthPasskeys } from "../client/sdk.gen";
import { sdkQuery } from "../query";

/** The session's passkeys. */
const passkeysQuery = sdkQuery(getApiAuthPasskeys, getApiAuthPasskeysQueryKey)();

export function usePasskeys() {
  return useQuery(passkeysQuery);
}
