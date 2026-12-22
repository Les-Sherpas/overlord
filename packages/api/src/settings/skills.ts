import {
  type QueryClient,
  useIsMutating,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import {
  getApiSkillsDroppedEntriesQueryKey,
  getApiSkillsQueryKey,
} from "../client/@tanstack/react-query.gen";
import {
  deleteApiSkillsDroppedEntries,
  getApiSkills,
  getApiSkillsDroppedEntries,
  postApiSkillsEnabled,
} from "../client/sdk.gen";
import type { Skills, SkillsEnabled } from "../client/types.gen";
import { sdkQuery } from "../query";
import { invalidateRoleAccess } from "./roleAccess";

/** Every skill omp lists for a session, and the turned-off ones of its marketplaces and `~/.agents/skills`, each with where it comes from. */
export const skillsQuery = sdkQuery(getApiSkills, getApiSkillsQueryKey);

export function useSkills() {
  return useQuery(skillsQuery());
}

async function readAgain(queryClient: QueryClient) {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: skillsQuery().queryKey }),
    invalidateRoleAccess(queryClient),
  ]);
}

/** `list` with the skills `names` on or off. */
export function skillsWithEnabled(
  list: Skills,
  names: readonly string[],
  enabled: boolean,
): Skills {
  return { skills: list.skills.map((s) => (names.includes(s.name) ? { ...s, enabled } : s)) };
}

const skillsWrite = { exact: true, mutationKey: ["skills", "enabled"] } as const;

/**
 * Turns skills on or off. The list shows the change at once (a read of it runs omp twice), goes back to what it
 * was when overlordd refuses, and is read again either way. Only one write can change the shared list at a time.
 */
export function useSetSkillsEnabled(callbacks: {
  readonly onSet: (names: readonly string[], enabled: boolean) => void;
  readonly onFailed: (error: unknown) => void;
}) {
  const queryClient = useQueryClient();
  const key = skillsQuery().queryKey;
  const busy = useIsMutating(skillsWrite) > 0;
  const { mutate } = useMutation<
    SkillsEnabled,
    unknown,
    { readonly names: string[]; readonly enabled: boolean },
    Skills | undefined
  >({
    mutationFn: async ({ names, enabled }) =>
      (await postApiSkillsEnabled({ body: { enabled, names }, throwOnError: true })).data,
    mutationKey: skillsWrite.mutationKey,
    onError: (error, _set, was) => {
      queryClient.setQueryData(key, was);
      callbacks.onFailed(error);
    },
    onMutate: async ({ names, enabled }) => {
      await queryClient.cancelQueries({ queryKey: key });
      const was = queryClient.getQueryData<Skills>(key);
      if (was !== undefined) {
        queryClient.setQueryData(key, skillsWithEnabled(was, names, enabled));
      }
      return was;
    },
    onSettled: () => readAgain(queryClient),
    onSuccess: ({ names, enabled }) => callbacks.onSet(names, enabled),
  });
  return {
    busy,
    setEnabled: (names: string[], enabled: boolean) => {
      // The cache marks the write pending synchronously, before React redraws the controls.
      if (names.length > 0 && queryClient.isMutating(skillsWrite) === 0) {
        mutate({ enabled, names });
      }
    },
  };
}

/** The role skill entries naming a removed skill source that the boot migration could not resolve and dropped. */
export const droppedSkillEntriesQuery = sdkQuery(
  getApiSkillsDroppedEntries,
  getApiSkillsDroppedEntriesQueryKey,
);

export function useDroppedSkillEntries() {
  return useQuery(droppedSkillEntriesQuery());
}

/** Forgets the dropped entries; the list is read again either way. */
export function useDismissDroppedSkillEntries() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => (await deleteApiSkillsDroppedEntries({ throwOnError: true })).data,
    onSettled: () =>
      queryClient.invalidateQueries({ queryKey: droppedSkillEntriesQuery().queryKey }),
  });
}
