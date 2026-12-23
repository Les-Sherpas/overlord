import { queryOptions } from "@tanstack/react-query";
import { getApiModelsQueryKey } from "./client/@tanstack/react-query.gen";
import { getApiModels } from "./client/sdk.gen";
import { sdkQuery } from "./query";

const MODEL_READ = sdkQuery(getApiModels, getApiModelsQueryKey);
/** overlordd reads its model catalogs at most once a minute; the page asks no more often. */
const MODELS_STALE_MS = 60_000;

export const modelsQuery = queryOptions({
  ...MODEL_READ(),
  staleTime: MODELS_STALE_MS,
});

export const embeddingModelsQuery = queryOptions({
  ...MODEL_READ({ query: { kind: "embedding" } }),
  staleTime: MODELS_STALE_MS,
});

export const commandModelsQuery = queryOptions({
  ...MODEL_READ({ query: { kind: "command" } }),
  staleTime: MODELS_STALE_MS,
});

export const vigieModelsQuery = queryOptions({
  ...MODEL_READ({ query: { kind: "vigie" } }),
  staleTime: MODELS_STALE_MS,
});
