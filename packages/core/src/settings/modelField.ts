import { messageOf } from "@overlord/api/errors";
import { embeddingModelsQuery, modelsQuery, vigieModelsQuery } from "@overlord/api/models";
import { useQuery } from "@tanstack/react-query";
import { useContext, useMemo } from "react";
import {
  isModelSelectionAvailable,
  type ModelEfforts,
  modelName,
  splitModelSelection,
} from "../models";
import { type ControlProps, MainModel, useField } from "./control";
import { inheritance, inherits } from "./rows";

const NO_EFFORTS: ModelEfforts = {};

const CATALOG_BY_ROW: Readonly<Record<string, typeof modelsQuery>> = {
  "memory.api-model": embeddingModelsQuery,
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
  const noTools = row.id === "watchers.model" ? catalog?.no_tools : undefined;
  const listed = useMemo(
    () =>
      noTools?.length
        ? catalog?.models.filter((model) => !noTools.includes(model))
        : catalog?.models,
    [catalog, noTools],
  );
  const efforts =
    catalog === undefined
      ? undefined
      : (catalog[EFFORTS_BY_ROW[row.id] ?? "efforts"] ?? NO_EFFORTS);
  const { main, vocab } = useContext(MainModel);
  const inherited = inheritance(row, main, vocab);
  const serverValue = row.value ?? "";
  const stored = inherited !== null && inherits(row) ? "" : serverValue;
  const [attempted, setAttempted] = useField<string | undefined>(serverValue, landed, undefined);
  const off = row.control.k === "model" ? row.control.off : undefined;
  const defaultModel = splitModelSelection(row.default ?? "", listed).model;
  const canWrite = (next: string) =>
    next === off || isModelSelectionAvailable(next, listed, efforts);
  const pick = (next: string | null) => {
    if (next === null) {
      setAttempted(undefined);
      reset?.();
    } else if (canWrite(next)) {
      setAttempted(next);
      write(next);
    }
  };
  return {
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
    rejected: error !== undefined && attempted !== undefined && attempted !== stored,
    retry: attempted !== undefined && canWrite(attempted) ? () => pick(attempted) : undefined,
    revert: () => setAttempted(undefined),
    value: (disabled || error !== undefined ? (attempted ?? stored) : stored) || null,
    unforced:
      row.control.k === "model" && row.control.enforce === "tool"
        ? models.data?.no_tool_choice
        : undefined,
  };
}
