/**
 * The roles' prompts as overlordd serves them (`/api/roles`, `/api/parts`): the reads Settings → Roles draws, and the
 * one write path every edit of a part takes, a preview that answers its blast radius then the write that restates the
 * preview's confirm.
 */
import { type QueryClient, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  getApiPartsByIdQueryKey,
  getApiPartsQueryKey,
  getApiRolesQueryKey,
} from "../client/@tanstack/react-query.gen";
import {
  deleteApiPartsByIdBlocksByBlock,
  deleteApiPartsByIdRulesByRule,
  getApiParts,
  getApiPartsById,
  getApiRoles,
  postApiPartsByIdPreview,
  postApiPartsByIdRules,
  putApiPartsByIdBlocksByBlock,
  putApiPartsByIdRulesByRule,
} from "../client/sdk.gen";
import type { BlastRadiusV1, ConfirmV1, PartChangeV1, PartWrittenV1 } from "../client/types.gen";
import { sdkQuery } from "../query";

const readRoles = sdkQuery(getApiRoles, getApiRolesQueryKey);
const readParts = sdkQuery(getApiParts, getApiPartsQueryKey);
const readPart = sdkQuery(getApiPartsById, getApiPartsByIdQueryKey);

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

/** The edits of a part Settings → Roles makes: a block set or reset, a rule added, patched or deleted. */
export type PartEdit = Extract<
  PartChangeV1,
  { readonly op: "setBlock" | "resetBlock" | "addRule" | "editRule" | "deleteRule" }
>;

/** Reads the roles, the parts and every part again: one write can change the counts and text of any of them. */
export async function invalidatePrompts(queryClient: QueryClient): Promise<void> {
  await Promise.all(
    ["getApiRoles", "getApiParts", "getApiPartsById"].map((_id) =>
      queryClient.invalidateQueries({ queryKey: [{ _id }] }),
    ),
  );
}

/** What `edit` would do to part `id`, nothing saved: the confirm its write restates, who it reaches, its problems. */
export async function previewPart(
  project: string,
  id: string,
  edit: PartEdit,
): Promise<BlastRadiusV1> {
  return (
    await postApiPartsByIdPreview({
      body: { change: edit },
      path: { id },
      query: { project },
      throwOnError: true,
    })
  ).data;
}

/** `edit` on part `id`, saved under the `confirm` its preview answered, with `note` for the part's history. */
export async function writePart({
  project,
  id,
  edit,
  confirm,
  note,
}: {
  readonly project: string;
  readonly id: string;
  readonly edit: PartEdit;
  readonly confirm: ConfirmV1;
  readonly note: string;
}): Promise<PartWrittenV1> {
  const query = { project };
  const said = note.trim() === "" ? {} : { note: note.trim() };
  switch (edit.op) {
    case "setBlock":
      return (
        await putApiPartsByIdBlocksByBlock({
          body: { confirm, text: edit.text, ...said },
          path: { block: edit.block, id },
          query,
          throwOnError: true,
        })
      ).data;
    case "resetBlock":
      return (
        await deleteApiPartsByIdBlocksByBlock({
          body: { confirm, ...said },
          path: { block: edit.block, id },
          query,
          throwOnError: true,
        })
      ).data;
    case "addRule": {
      const { op: _op, ...rule } = edit;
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
      const { op: _op, rule, ...patch } = edit;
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
          path: { id, rule: edit.rule },
          query,
          throwOnError: true,
        })
      ).data;
  }
}

/** The preview and the write of an edit of part `id`, each a mutation; a landed write reads every role and part again. */
export function usePartWrites(project: string, id: string) {
  const queryClient = useQueryClient();
  const preview = useMutation({
    mutationFn: (edit: PartEdit) => previewPart(project, id, edit),
  });
  const write = useMutation({
    mutationFn: ({
      edit,
      confirm,
      note,
    }: {
      readonly edit: PartEdit;
      readonly confirm: ConfirmV1;
      readonly note: string;
    }) => writePart({ confirm, edit, id, note, project }),
    onSuccess: () => invalidatePrompts(queryClient),
  });
  return { preview, write };
}
