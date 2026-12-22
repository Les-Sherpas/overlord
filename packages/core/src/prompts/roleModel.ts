import type { RoleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useRoleModelWrite } from "@overlord/api/prompts/roles";
import { useQuery } from "@tanstack/react-query";
import { modelName, splitModelSelection } from "../models";

/** Say what a new session starts on, not what a live one runs. */
export function roleModelSummary(role: RoleV1, listed: readonly string[] | undefined): string {
  const starts = splitModelSelection(role.model.startsOn ?? "", listed);
  const on =
    starts.model === ""
      ? "the agent's default model"
      : `${modelName(starts.model)}${starts.effort === null ? "" : ` at ${starts.effort} effort`}`;
  return `A new ${role.word} starts on ${on}; a live one keeps the model it runs.`;
}

export function useRoleModel(project: string, role: RoleV1, leadSelector: string | null) {
  const models = useQuery(modelsQuery);
  const write = useRoleModelWrite(project);
  const listed = models.data?.models;
  const stored = write.isPending ? write.variables : role.model;
  const inherited =
    role.role === "lead" ? (role.model.model === null ? role.model.startsOn : null) : leadSelector;
  return {
    efforts: models.data?.efforts,
    error: write.isError ? messageOf(write.error) : null,
    inheritedModel: inherited === null ? null : splitModelSelection(inherited, listed).model,
    listed,
    model: stored.model,
    effort: stored.effort,
    modelsError: models.isError ? messageOf(models.error) : null,
    pending: models.isPending,
    saving: write.isPending,
    save: (model: string | null, effort: string | null) =>
      write.mutate({ effort, model, role: role.role }),
    startsOn: roleModelSummary(role, listed),
  };
}
