import type { SessionModel } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  commandModelsQuery,
  embeddingModelsQuery,
  modelsQuery,
  vigieModelsQuery,
} from "@overlord/api/models";
import { useQuery } from "@tanstack/react-query";
import { useContext, useMemo } from "react";
import {
  isModelPairAvailable,
  type ModelEfforts,
  modelName,
  modelSelection,
  splitModelSelection,
} from "../models";
import { type ControlProps, MainModel, useField } from "./control";
import { inheritance, inherits } from "./rows";

const NO_EFFORTS: ModelEfforts = {};

const CATALOG_BY_ROW: Readonly<Record<string, typeof modelsQuery>> = {
  "memory.api-model": embeddingModelsQuery,
  "navigator.model": commandModelsQuery,
  "footprint.model": commandModelsQuery,
  "schedules.model": commandModelsQuery,
  "scout.model": vigieModelsQuery,
  "models.default": vigieModelsQuery,
  "replies.model": vigieModelsQuery,
};

/** Background rows need their transport's allowable subset of the OMP ladder. */
const EFFORTS_BY_ROW: Readonly<Record<string, "thinking" | "command_efforts">> = {
  "watchers.model": "thinking",
  "scout.model": "thinking",
  "models.default": "thinking",
  "replies.model": "thinking",
  "navigator.model": "command_efforts",
  "footprint.model": "command_efforts",
  "schedules.model": "command_efforts",
};

/** A catalog choice writes immediately through the row, including its confirmation/reset and refusal handling. */
export function useModelField({
  row,
  write,
  reset,
  landed,
  disabled,
  error,
}: Pick<ControlProps, "row" | "write" | "reset" | "landed" | "disabled" | "error">) {
  const models = useQuery(CATALOG_BY_ROW[row.id] ?? modelsQuery);
  const catalog = models.data;
  const catalogModels = catalog?.models;
  const effortKind = EFFORTS_BY_ROW[row.id] ?? "efforts";
  const needsTools = ["watchers.model", "scout.model", "models.default"].includes(row.id);
  const noTools = needsTools ? catalog?.no_tools : undefined;
  const unavailable =
    effortKind === "thinking"
      ? catalog?.no_messages
      : effortKind === "command_efforts"
        ? catalog?.no_commands
        : undefined;
  const listed = useMemo(
    () =>
      noTools?.length || unavailable?.length
        ? catalogModels?.filter(
            (model) => !noTools?.includes(model) && !unavailable?.includes(model),
          )
        : catalogModels,
    [catalogModels, noTools, unavailable],
  );
  const efforts = catalog === undefined ? undefined : (catalog[effortKind] ?? NO_EFFORTS);
  const { main, modelChoices, vocab } = useContext(MainModel);
  const inherited = inheritance(row, main, vocab);
  const serverValue = row.value ?? "";
  const stored = inherited !== null && inherits(row) ? "" : serverValue;
  const storesSelector = row.id !== "model.fallback";
  const configured = modelChoices?.[row.id];
  const [attempted, setAttempted] = useField<SessionModel | undefined>(
    configured === undefined ? serverValue : JSON.stringify(configured),
    landed,
    undefined,
  );
  const off = row.control.k === "model" ? row.control.off : undefined;
  const defaultModel = splitModelSelection(row.default ?? "", catalogModels).model;
  const canWrite = (model: string, effort: string | null) =>
    (model === off && effort === null) ||
    (isModelPairAvailable(model, effort, listed, efforts) &&
      (!storesSelector ||
        effort === null ||
        catalogModels?.includes(modelSelection(model, effort)) !== true));
  const pick = (model: string | null, thinking: string | null) => {
    if (model === null) {
      setAttempted(undefined);
      reset?.();
    } else if (canWrite(model, thinking)) {
      const pair = { model, thinking };
      setAttempted(pair);
      write(modelSelection(model, thinking), pair);
    }
  };
  const choice = (disabled || error !== undefined ? attempted : undefined) ?? configured;
  const value =
    choice === undefined
      ? splitModelSelection(stored, catalogModels)
      : { model: choice.model, effort: choice.thinking };
  return {
    catalogModels,
    efforts,
    fallback:
      reset === null
        ? undefined
        : (inherited ?? (defaultModel === "" ? "No model" : `Default: ${modelName(defaultModel)}`)),
    hint: models.isError ? messageOf(models.error) : (catalog?.notice ?? null),
    listed,
    loading: models.isPending,
    off,
    pick,
    rejected: error !== undefined && attempted !== undefined,
    retry:
      attempted !== undefined && canWrite(attempted.model, attempted.thinking)
        ? () => pick(attempted.model, attempted.thinking)
        : undefined,
    revert: () => setAttempted(undefined),
    model: value.model || null,
    effort: value.effort,
    storesSelector,
    unforced:
      row.control.k === "model" && row.control.enforce === "tool"
        ? models.data?.no_tool_choice
        : undefined,
  };
}
