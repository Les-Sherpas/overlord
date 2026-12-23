/**
 * The roles' prompts as overlordd serves them (`/api/roles`, `/api/parts`): the reads Settings → Roles draws, and the
 * one write path every change takes, a preview that answers its blast radius then the write that restates the
 * preview's confirm. A change is an op on a part (an edit, a fork, a promotion, a deletion) or a role's new stack.
 */
import { type QueryClient, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getApiPartsByIdQueryKey,
  getApiPartsByIdRevisionsQueryKey,
  getApiPartsQueryKey,
  getApiRolesQueryKey,
} from "../client/@tanstack/react-query.gen";
import {
  deleteApiPartsById,
  deleteApiPartsByIdBlocksByBlock,
  deleteApiPartsByIdRulesByRule,
  getApiParts,
  getApiPartsById,
  getApiPartsByIdRevisions,
  getApiRoles,
  postApiParts,
  postApiPartsByIdFork,
  postApiPartsByIdPreview,
  postApiPartsByIdReset,
  postApiPartsByIdRestore,
  postApiPartsByIdRules,
  postApiPartsByIdRulesByRuleRestore,
  postApiRolesByRoleStackPreview,
  putApiPartsByIdBlocksByBlock,
  putApiPartsByIdRulesByRule,
  putApiRolesByRoleModel,
  putApiRolesByRoleStack,
} from "../client/sdk.gen";
import type {
  BlastRadiusV1,
  ConfirmV1,
  EffortV1,
  PartChangeV1,
  PartKindV1,
  PartWrittenV1,
  PositionV1,
  Profile,
  RoleModelBodyV1,
  RoleModelV1,
  RolesV1,
  StackIncludeBodyV1,
  StackWrittenV1,
} from "../client/types.gen";
import { sdkQuery } from "../query";

const readRoles = sdkQuery(getApiRoles, getApiRolesQueryKey);
const readParts = sdkQuery(getApiParts, getApiPartsQueryKey);
const readPart = sdkQuery(getApiPartsById, getApiPartsByIdQueryKey);
const readRevisions = sdkQuery(getApiPartsByIdRevisions, getApiPartsByIdRevisionsQueryKey);

/** Every role with its stack of parts in reading order and its sessions. */
export function useRoles(project: string) {
  return useQuery(readRoles({ query: { project } }));
}

/** Every part with who reads it, its rule counts and its revision. */
export function useParts(project: string) {
  return useQuery(readParts({ query: { project } }));
}

/** One part's text: a ruled part's header, rules and footer, a prose part's body. */
export function usePart(project: string, id: string, enabled: boolean) {
  return useQuery({ ...readPart({ path: { id }, query: { project } }), enabled });
}

/** Every save of a part, oldest first, each block by block and rule by rule as it reads over today's shipped text. */
export function useRevisions(project: string, id: string, enabled: boolean) {
  return useQuery({ ...readRevisions({ path: { id }, query: { project } }), enabled });
}

/**
 * Part `id` as overlordd answers it now, never the cache, which takes the answer: what a draft is checked against
 * right before its save, so an edit typed over an older text is caught.
 */
export function freshPart(queryClient: QueryClient, project: string, id: string) {
  return queryClient.fetchQuery({
    ...readPart({ path: { id }, query: { project } }),
    staleTime: 0,
  });
}

/** Every role's stack as overlordd answers it now, never the cache: where a new shared part goes in each. */
export function freshRoles(queryClient: QueryClient, project: string) {
  return queryClient.fetchQuery({ ...readRoles({ query: { project } }), staleTime: 0 });
}

/**
 * Every role's stack read anew on demand (`mutateAsync`), with its pending state and error: the last step of a form
 * that places a new shared part in the stacks.
 */
export function useFreshRoles(project: string) {
  const queryClient = useQueryClient();
  return useMutation({ mutationFn: () => freshRoles(queryClient, project) });
}

/** The edits of a part's text: a block set or reset, a rule added, patched or deleted. */
export type PartEdit = Extract<
  PartChangeV1,
  { readonly op: "setBlock" | "resetBlock" | "addRule" | "editRule" | "deleteRule" }
>;

/**
 * An op on a part Settings → Roles makes: an edit of its text, a fork for a role, a promotion, its deletion, and from
 * its history a restore of the part or of one rule, or the shipped part again.
 */
export type PartChange =
  | PartEdit
  | Extract<
      PartChangeV1,
      { readonly op: "fork" | "promote" | "delete" | "restore" | "restoreRule" | "reset" }
    >;

/**
 * A change previewed then written: an op on part `part`, or role `role`'s stack set to `includes`, built over the
 * stack of `revision` (`RoleV1.revision`). A stack write carries the whole stack: one built over an older revision
 * than the preview's would put back what changed since, so it is refused before it is written.
 */
export type PromptChange =
  | { readonly on: "part"; readonly part: string; readonly change: PartChange }
  | {
      readonly on: "stack";
      readonly role: Profile;
      readonly includes: readonly StackIncludeBodyV1[];
      readonly revision: number;
    };

/** What a write answers: the part it is about (a fork's or a promotion's new one), or the role whose stack it set. */
export type PromptWritten = PartWrittenV1 | StackWrittenV1;

/** Reads the roles, the parts, every part and its history again: one write can change any of them. */
export async function invalidatePrompts(queryClient: QueryClient): Promise<void> {
  await Promise.all(
    ["getApiRoles", "getApiParts", "getApiPartsById", "getApiPartsByIdRevisions"].map((_id) =>
      queryClient.invalidateQueries({ queryKey: [{ _id }] }),
    ),
  );
}

/** What `change` would do, nothing saved: the confirm its write restates, who it reaches, its problems. */
export async function previewChange(project: string, change: PromptChange): Promise<BlastRadiusV1> {
  const query = { project };
  if (change.on === "stack") {
    return (
      await postApiRolesByRoleStackPreview({
        body: { includes: [...change.includes] },
        path: { role: change.role },
        query,
        throwOnError: true,
      })
    ).data;
  }
  return (
    await postApiPartsByIdPreview({
      body: { change: change.change },
      path: { id: change.part },
      query,
      throwOnError: true,
    })
  ).data;
}

/** Op `op` on part `id`, saved under `confirm`, with `said` (a note for the part's history, or nothing). */
async function writePartChange({
  project,
  id,
  op,
  confirm,
  said,
}: {
  readonly project: string;
  readonly id: string;
  readonly op: PartChange;
  readonly confirm: ConfirmV1;
  readonly said: { readonly note?: string };
}): Promise<PartWrittenV1> {
  const query = { project };
  switch (op.op) {
    case "setBlock":
      return (
        await putApiPartsByIdBlocksByBlock({
          body: { confirm, text: op.text, ...said },
          path: { block: op.block, id },
          query,
          throwOnError: true,
        })
      ).data;
    case "resetBlock":
      return (
        await deleteApiPartsByIdBlocksByBlock({
          body: { confirm, ...said },
          path: { block: op.block, id },
          query,
          throwOnError: true,
        })
      ).data;
    case "addRule": {
      const { op: _op, ...rule } = op;
      return (
        await postApiPartsByIdRules({
          body: { ...rule, confirm, ...said },
          path: { id },
          query,
          throwOnError: true,
        })
      ).data;
    }
    case "editRule": {
      const { op: _op, rule, ...patch } = op;
      return (
        await putApiPartsByIdRulesByRule({
          body: { ...patch, confirm, ...said },
          path: { id, rule },
          query,
          throwOnError: true,
        })
      ).data;
    }
    case "deleteRule":
      return (
        await deleteApiPartsByIdRulesByRule({
          body: { confirm, ...said },
          path: { id, rule: op.rule },
          query,
          throwOnError: true,
        })
      ).data;
    case "fork":
      return (
        await postApiPartsByIdFork({
          body: { confirm, role: op.role, ...said },
          path: { id },
          query,
          throwOnError: true,
        })
      ).data;
    case "promote": {
      const { op: _op, id: newId, title, roles, rules, block } = op;
      return (
        await postApiParts({
          body: {
            confirm,
            from: {
              part: id,
              ...(rules === undefined ? {} : { rules }),
              ...(block === undefined ? {} : { block }),
            },
            id: newId,
            roles,
            title,
            ...said,
          },
          query,
          throwOnError: true,
        })
      ).data;
    }
    case "delete":
      return (
        await deleteApiPartsById({
          body: { confirm, ...said },
          path: { id },
          query,
          throwOnError: true,
        })
      ).data;
    case "restore":
      return (
        await postApiPartsByIdRestore({
          body: { confirm, rev: op.rev, ...said },
          path: { id },
          query,
          throwOnError: true,
        })
      ).data;
    case "restoreRule":
      return (
        await postApiPartsByIdRulesByRuleRestore({
          body: { confirm, rev: op.rev, ...said },
          path: { id, rule: op.rule },
          query,
          throwOnError: true,
        })
      ).data;
    case "reset":
      return (
        await postApiPartsByIdReset({
          body: { confirm, ...said },
          path: { id },
          query,
          throwOnError: true,
        })
      ).data;
  }
}

/**
 * `change` saved under the `confirm` its preview answered, with `note` for the part's history. A role's stack keeps
 * no note: its revision records who saved it.
 */
export async function writeChange({
  project,
  change,
  confirm,
  note,
}: {
  readonly project: string;
  readonly change: PromptChange;
  readonly confirm: ConfirmV1;
  readonly note: string;
}): Promise<PromptWritten> {
  if (change.on === "stack") {
    return (
      await putApiRolesByRoleStack({
        body: { confirm, includes: [...change.includes] },
        path: { role: change.role },
        query: { project },
        throwOnError: true,
      })
    ).data;
  }
  const said = note.trim() === "" ? {} : { note: note.trim() };
  return writePartChange({ confirm, id: change.part, op: change.change, project, said });
}

/** The preview and the write of a change, each a mutation; a landed write reads every role and part again. */
export function usePromptWrites(project: string) {
  const queryClient = useQueryClient();
  const preview = useMutation({
    mutationFn: (change: PromptChange) => previewChange(project, change),
  });
  const write = useMutation({
    mutationFn: ({
      change,
      confirm,
      note,
    }: {
      readonly change: PromptChange;
      readonly confirm: ConfirmV1;
      readonly note: string;
    }) => writeChange({ change, confirm, note, project }),
    onSuccess: () => invalidatePrompts(queryClient),
  });
  return { preview, write };
}

/** A new shared part as its form gives it: empty, of `kind`, read by `roles` at their places. */
export type NewSharedPart = {
  readonly id: string;
  readonly title: string;
  readonly kind: PartKindV1;
  readonly roles: readonly PositionV1[];
};

/**
 * Creates an empty shared part. It changes no role's text, so it takes no preview and no confirm; the roles reading it
 * read nothing new until it has text.
 */
export function useCreatePart(project: string) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async (part: NewSharedPart): Promise<PartWrittenV1> =>
      (
        await postApiParts({
          body: { id: part.id, kind: part.kind, roles: [...part.roles], title: part.title },
          query: { project },
          throwOnError: true,
        })
      ).data,
    onSuccess: () => invalidatePrompts(queryClient),
  });
}

/** A role's exact model and effort; null leaves that part of its configuration unset. */
export type RoleModelChange = {
  readonly role: Profile;
  readonly model: string | null;
  readonly effort: string | null;
};

const LEGACY_ROLE_EFFORTS: readonly EffortV1[] = [
  "off",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
  "auto",
];

/** Keep the v1 enum readable by old clients; newer OMP values travel in the separate field. */
function roleModelBody({ model, effort }: RoleModelChange): RoleModelBodyV1 {
  const legacy = LEGACY_ROLE_EFFORTS.find((level) => level === effort) ?? null;
  return effort === null || legacy !== null
    ? { effort: legacy, model }
    : { configuredEffort: effort, effort: null, model };
}

/**
 * Sets a role's model and effort: new sessions of the role start on them, live ones keep theirs. It changes no prompt,
 * so it takes no preview. A landed write puts its answer in the roles read at once, then reads the roles again: what
 * a role following the main session's starts on moves with the main session's.
 */
export function useRoleModelWrite(project: string) {
  const queryClient = useQueryClient();
  const queryKey = getApiRolesQueryKey({ query: { project } });
  return useMutation({
    mutationKey: queryKey,
    mutationFn: async (change: RoleModelChange): Promise<RoleModelV1> =>
      (
        await putApiRolesByRoleModel({
          body: roleModelBody(change),
          path: { role: change.role },
          query: { project },
          throwOnError: true,
        })
      ).data,
    onSuccess: (model, { role }) => {
      queryClient.setQueryData<RolesV1>(queryKey, (read) =>
        read === undefined
          ? read
          : { ...read, roles: read.roles.map((r) => (r.role === role ? { ...r, model } : r)) },
      );
      return queryClient.invalidateQueries({ exact: true, queryKey });
    },
  });
}
