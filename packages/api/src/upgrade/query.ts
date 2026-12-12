import { queryOptions } from "@tanstack/react-query";
import { getApiUpgradeQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiUpgrade } from "../client/sdk.gen";
import { sdkQuery } from "../query";

/**
 * The upgrade's status: the change stream's `upgrade` topic re-reads it as the upgrade moves, and the stream's reopen
 * after overlordd's restart reads it from the new release.
 */
export const upgradeQuery = queryOptions(sdkQuery(getApiUpgrade, getApiUpgradeQueryKey)());
