import { getApiMimicQueryKey } from "../client/@tanstack/react-query.gen";
import { getApiMimic } from "../client/sdk.gen";
import { sdkQuery } from "../query";

const readMimic = sdkQuery(getApiMimic, getApiMimicQueryKey);

/** The Mimic card's read; the change stream's `mimic` topic re-reads it when Mimic's state moves. */
export function mimicQuery(project: string) {
  return readMimic({ query: { project } });
}
