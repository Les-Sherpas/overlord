import type { RoleV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { modelsQuery } from "@overlord/api/models";
import { useRoleModelWrite } from "@overlord/api/prompts/roles";
import { useQuery } from "@tanstack/react-query";
import { catalogModelName, splitModelSelection } from "../models";

/** Prefer the exact launch pair; only an older daemon's display selector needs to be split. */
function launchChoice(config: RoleV1["model"] | null, listed: readonly string[] | undefined) {
  if (config?.startsOnModel != null) {
    return { effort: config.startsOnEffort ?? null, model: config.startsOnModel };
  }
  return config?.startsOn == null
    ? { effort: null, model: null }
    : splitModelSelection(config.startsOn, listed);
}

/** Say what a new session starts on, not what a live one runs. */
export function roleModelSummary(role: RoleV1, listed: readonly string[] | undefined): string {
  if (role.model.launchError != null) {
    return `Launch unavailable for a new ${role.word}: ${role.model.launchError}. A live one keeps the model it runs.`;
  }
  const { model, effort } = launchChoice(role.model, listed);
  const on =
    model === null
      ? "the agent's default model"
      : `${catalogModelName(model)}${effort === null ? "" : ` at ${effort} effort`}`;
  return `A new ${role.word} starts on ${on}; a live one keeps the model it runs.`;
}

export function useRoleModel(project: string, role: RoleV1, leadModel: RoleV1["model"] | null) {
  const models = useQuery(modelsQuery);
  const write = useRoleModelWrite(project);
  const listed = models.data?.models;
  const pending = write.isPending ? write.variables : undefined;
  const inherited = role.role === "lead" ? null : leadModel;
  const inheritedModel =
    (role.model.model === null ? launchChoice(role.model, listed).model : null) ??
    inherited?.model ??
    launchChoice(inherited, listed).model;
  const effort =
    pending === undefined ? (role.model.configuredEffort ?? role.model.effort) : pending.effort;
  return {
    effort,
    efforts: models.data?.efforts,
    error: write.isError ? messageOf(write.error) : null,
    inheritedModel,
    launchUnavailable: role.model.launchError != null,
    listed,
    model: pending === undefined ? role.model.model : pending.model,
    modelsError: models.isError ? messageOf(models.error) : null,
    pending: models.isPending,
    saving: write.isPending,
    save: (model: string | null, effort: string | null) =>
      write.mutate({ effort, model, role: role.role }),
    startsOn: roleModelSummary(role, listed),
  };
}
