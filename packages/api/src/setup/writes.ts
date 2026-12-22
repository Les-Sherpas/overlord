import {
  type QueryClient,
  useIsMutating,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import { postApiSetupModelsMimic, postApiWorkspaces } from "../client/sdk.gen";
import type { Preflight } from "../client/types.gen";
import { modelsQuery } from "../models";
import { workspacesQuery } from "../shell/query";
import { preflightQuery } from "./query";

/** The create mutation's key: the page reads whether one runs. */
const CREATE_WORKSPACE_KEY = ["setup", "create"] as const;

/** Whether a workspace create runs, anywhere on the page. */
export function useCreatingWorkspace(): boolean {
  return useIsMutating({ mutationKey: CREATE_WORKSPACE_KEY }) > 0;
}

/**
 * Whether a refused create left workspace `project` recorded, from the workspaces read again; null when that read
 * fails too, so whether anything was created is not known.
 */
async function recordedAfterRefusal(
  queryClient: QueryClient,
  project: string,
): Promise<boolean | null> {
  try {
    // Staleness alone still joins an in-flight read that may have started before the create.
    await queryClient.cancelQueries({ queryKey: workspacesQuery.queryKey, exact: true });
    const after = await queryClient.fetchQuery({ ...workspacesQuery, staleTime: 0 });
    return after.some((r) => r.key === project);
  } catch {
    return null;
  }
}

/**
 * Creates the workspace of `project` and starts its main session on `model`. A refusal is handed on with whether the
 * workspace was recorded anyway (`recorded`, null when that is not known). A create that worked reads the workspaces
 * again, then `onCreated` runs while the mutation is still pending.
 */
export function useCreateWorkspace(
  project: string,
  callbacks: {
    readonly onMutate: () => void;
    readonly onRefused: (error: unknown, recorded: boolean | null) => void;
    readonly onCreated: () => Promise<void>;
  },
) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (body: { readonly model: string; readonly name: string }) =>
      (await postApiWorkspaces({ body, query: { project }, throwOnError: true })).data,
    mutationKey: CREATE_WORKSPACE_KEY,
    onError: async (e) => callbacks.onRefused(e, await recordedAfterRefusal(queryClient, project)),
    onMutate: callbacks.onMutate,
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: workspacesQuery.queryKey });
      await callbacks.onCreated();
    },
  });
}

/**
 * Connects Mimic: overlordd checks the key with Mimic, keeps both, and answers the preflight it read again, which the
 * form then shows with the models Mimic lists.
 */
export function useConnectMimic(onConnected: () => void) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (body: { readonly url: string; readonly key: string }) =>
      (await postApiSetupModelsMimic({ body, throwOnError: true })).data,
    onSuccess: (preflight: Preflight) => {
      onConnected();
      queryClient.setQueryData(preflightQuery.queryKey, preflight);
      void queryClient.invalidateQueries({ queryKey: modelsQuery.queryKey });
    },
  });
}
