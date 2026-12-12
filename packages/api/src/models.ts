import { queryOptions } from "@tanstack/react-query";
import { getApiModelsQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiModels } from "./client/sdk.gen";
import { sdkQuery } from "./query";

/** overlordd reads its model catalog at most once a minute; the page asks no more often. */
const MODELS_STALE_MS = 60_000;

export const modelsQuery = queryOptions({
  ...sdkQuery(getApiModels, getApiModelsQueryKey)(),
  staleTime: MODELS_STALE_MS,
});
