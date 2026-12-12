import { type QueryKey, queryOptions } from "@tanstack/react-query";

/**
 * A query factory over one generated sdk read and its generated key: `sdkQuery(getApiX, getApiXQueryKey)(options)`.
 * Every hand-written read goes through here because the generated `…Options` type `queryFn` as optional, which
 * `useQuery` refuses under `exactOptionalPropertyTypes`; the sdk call under the generated key is what they would run.
 * A factory adds its own extras (`staleTime`, `retry`) by spreading the result into `queryOptions`.
 */
export function sdkQuery<TArgs extends [] | [object] | [object?], TData, TKey extends QueryKey>(
  read: (
    options: NonNullable<TArgs[0]> & { readonly signal: AbortSignal; readonly throwOnError: true },
  ) => Promise<{ readonly data: TData }>,
  key: (...args: TArgs) => TKey,
) {
  return (...args: TArgs) =>
    queryOptions({
      queryFn: async ({ signal }) => (await read({ ...args[0], signal, throwOnError: true })).data,
      queryKey: key(...args),
    });
}
