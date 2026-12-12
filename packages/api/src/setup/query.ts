import { queryOptions } from "@tanstack/react-query";
import { getApiSetupPreflightQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiSetupPreflight } from "../client/sdk.gen";
import { sdkQuery } from "../query";

/**
 * What `create` needs on this host. Each read probes the host, so it reads again only when the change stream's
 * `preflight` topic moves (models.yml or the session homes changed) or its `mimic` topic does (Mimic came up or went),
 * on "Check again", and on coming back to the tab. No automatic retry: a failed read shows at once, and "Check again" is
 * its retry.
 */
export const preflightQuery = queryOptions({
  ...sdkQuery(getApiSetupPreflight, getApiSetupPreflightQueryKey)(),
  refetchOnWindowFocus: "always",
  retry: false,
  staleTime: Number.POSITIVE_INFINITY,
});
