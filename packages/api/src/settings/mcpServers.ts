import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getApiMcpServersQueryKey } from "../client/@tanstack/react-query.gen";
import {
  getApiMcpServers,
  postApiMcpAuthLogin,
  postApiMcpAuthRedirect,
  postApiMcpServers,
  postApiMcpServersEnabled,
  postApiMcpServersRemove,
} from "../client/sdk.gen";
import type {
  McpLoginRelayed,
  McpLoginStarted,
  McpServer,
  McpServerAdd,
} from "../client/types.gen";
import { sdkQuery } from "../query";
import { invalidateRoleAccess } from "./roleAccess";

/** The servers of the agent dir's `mcp.json` with where each stands: mounted, disabled, login needed, or an error. */
export const mcpServersQuery = sdkQuery(getApiMcpServers, getApiMcpServersQueryKey);

export function useMcpServers() {
  return useQuery(mcpServersQuery());
}

/** Adds a server to `mcp.json`, then reads the list again. */
export function useAddMcpServer(callbacks: {
  readonly onAdded: (name: string) => void;
  readonly onFailed: (error: unknown) => void;
}) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (body: McpServerAdd) =>
      (await postApiMcpServers({ body, throwOnError: true })).data,
    onError: callbacks.onFailed,
    onSuccess: async ({ name }) => {
      callbacks.onAdded(name);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: mcpServersQuery().queryKey }),
        invalidateRoleAccess(queryClient),
      ]);
    },
  });
}

/** Removes a server from `mcp.json`, then reads the list again. */
export function useRemoveMcpServer(callbacks: {
  readonly onRemoved: (name: string) => void;
  readonly onFailed: (error: unknown) => void;
}) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (name: string) =>
      (await postApiMcpServersRemove({ body: { name }, throwOnError: true })).data,
    onError: callbacks.onFailed,
    onSuccess: async ({ name }) => {
      callbacks.onRemoved(name);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: mcpServersQuery().queryKey }),
        invalidateRoleAccess(queryClient),
      ]);
    },
  });
}

/** Enables or disables a server, then reads the list again. */
export function useSetMcpServerEnabled(callbacks: {
  readonly onSet: (name: string, enabled: boolean) => void;
  readonly onFailed: (error: unknown) => void;
}) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async ({ name, enabled }: { readonly name: string; readonly enabled: boolean }) =>
      (await postApiMcpServersEnabled({ body: { enabled, name }, throwOnError: true })).data,
    onError: callbacks.onFailed,
    onSuccess: async ({ name }, { enabled }) => {
      callbacks.onSet(name, enabled);
      await Promise.all([
        queryClient.invalidateQueries({ queryKey: mcpServersQuery().queryKey }),
        invalidateRoleAccess(queryClient),
      ]);
    },
  });
}

/**
 * Asks overlordd to start omp's login to the server `was` (as the list showed it): the authorization URL, at once; the
 * login goes on in overlordd and shows on the server's row. `target` is whatever the caller prepared to receive the
 * answer, handed back to both callbacks.
 */
export function useStartMcpLogin<TTarget>(callbacks: {
  readonly onStarted: (started: McpLoginStarted, was: McpServer, target: TTarget) => void;
  readonly onFailed: (error: unknown, was: McpServer, target: TTarget) => void;
}) {
  return useMutation({
    mutationFn: async ({ was }: { readonly was: McpServer; readonly target: TTarget }) =>
      (await postApiMcpAuthLogin({ body: { server: was.name }, throwOnError: true })).data,
    onError: (error, { target, was }) => callbacks.onFailed(error, was, target),
    onSuccess: (started, { target, was }) => callbacks.onStarted(started, was, target),
  });
}

/**
 * Hands overlordd the address a browser on another machine ended on after the login page of `server`: omp, waiting on
 * overlordd's machine, ends the login with it, and the server's row shows the end.
 */
export function useFinishMcpLogin(callbacks: {
  readonly onRelayed: (relayed: McpLoginRelayed) => void;
  readonly onFailed: (error: unknown, server: string) => void;
}) {
  return useMutation({
    mutationFn: async ({
      server,
      address,
    }: {
      readonly server: string;
      readonly address: string;
    }) => (await postApiMcpAuthRedirect({ body: { address, server }, throwOnError: true })).data,
    onError: (error, { server }) => callbacks.onFailed(error, server),
    onSuccess: callbacks.onRelayed,
  });
}
