import { sessionModelsQuery } from "@overlord/api/chat/query";
import { useSwitchModel } from "@overlord/api/chat/writes";
import type { GetApiSessionsByIdModelsResponse, ModelBody } from "@overlord/api/client/types.gen";
import { zModelBody } from "@overlord/api/client/zod.gen";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { z } from "zod";
import { nextHighlight } from "./highlight";

const zLevel = zModelBody.shape.thinkingLevel.unwrap();
export type PickerThinkingLevel = z.infer<typeof zLevel>;

/** An OMP `get_model_picker` row. A quick role has `role` and may have an explicit effort, but has no slider. */
const zRows = z.array(
  z.looseObject({
    provider: z.string(),
    id: z.string(),
    name: z.string(),
    roles: z
      .array(z.looseObject({ role: z.string(), label: z.string(), auto: z.boolean().optional() }))
      .optional(),
    thinking: z.array(zLevel).optional(),
    thinkingLevel: zLevel.optional(),
    overContext: z.boolean().optional(),
    current: z.boolean().optional(),
    role: z.string().optional(),
  }),
);
export type ModelRow = z.infer<typeof zRows>[number];

/** Validate as one list so malformed rows cannot shift the Recent boundary. */
function pickerRows(data: GetApiSessionsByIdModelsResponse) {
  return { ...data, rows: zRows.parse(data.rows) };
}

function bodyOf(row: ModelRow, chosenLevel: PickerThinkingLevel | undefined): ModelBody {
  // A regular row's level is a preview, not an instruction. Only a quick role's explicit effort or the user's
  // own choice goes back to OMP; otherwise its set_model decides the level.
  const level = chosenLevel ?? (row.role === undefined ? undefined : row.thinkingLevel);
  return {
    modelId: row.id,
    provider: row.provider,
    ...(row.role === undefined ? {} : { role: row.role }),
    ...(level === undefined ? {} : { thinkingLevel: level }),
  };
}

type ModelPickerSettings = {
  readonly disabled: boolean;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly query: string;
  readonly onQueryChange: (query: string) => void;
};

export function useModelPicker(
  session: string,
  project: string,
  { disabled, open, onOpenChange, onQueryChange, query }: ModelPickerSettings,
) {
  const [highlight, setHighlight] = useState(0);
  const [effort, setEffort] = useState<{ row: ModelRow; level: PickerThinkingLevel }>();
  const picker = useQuery({
    enabled: open && !disabled,
    ...sessionModelsQuery({ path: { id: session }, query: { project, query } }),
    refetchOnWindowFocus: false,
    select: pickerRows,
  });
  // A cached quick role can point to an old model or effort. Wait for this open/query's answer before allowing a pick.
  const data = picker.isSuccess && picker.fetchStatus === "idle" ? picker.data : undefined;
  const rows = data?.rows ?? [];
  const at = Math.min(highlight, Math.max(rows.length - 1, 0));
  const row = rows[at];
  const chosenLevel = effort !== undefined && effort.row === row ? effort.level : undefined;
  const clearSelection = () => {
    setHighlight(0);
    setEffort(undefined);
  };
  const switchModel = useSwitchModel(session, project, () => {
    clearSelection();
    if (open) {
      onOpenChange(false);
    }
  });
  const pending = switchModel.isPending;

  const highlightRow = (next: number) => {
    if (!pending && next !== at) {
      setHighlight(next);
      setEffort(undefined);
    }
  };

  return {
    at,
    pickedLevel: chosenLevel ?? row?.thinkingLevel,
    levels: row?.thinking,
    listError: picker.error,
    loaded: data !== undefined,
    switchError: switchModel.error,
    pending,
    chooseLevel: (level: PickerThinkingLevel) => {
      if (row !== undefined && !pending) {
        setEffort({ row, level });
      }
    },
    pickHighlighted: () => {
      if (row === undefined || pending) {
        return;
      }
      switchModel.mutate({
        body: bodyOf(row, chosenLevel),
        path: { id: session },
        query: { project },
      });
    },
    recent: data?.recent ?? 0,
    rows,
    total: data?.total ?? 0,
    highlightRow,
    moveHighlight: (step: 1 | -1) => highlightRow(nextHighlight(at, step, rows.length)),
    changeOpen: (next: boolean) => {
      if (next && !pending) {
        switchModel.reset();
      }
      clearSelection();
      onOpenChange(next);
    },
    changeQuery: (next: string) => {
      if (pending) {
        return;
      }
      clearSelection();
      switchModel.reset();
      onQueryChange(next);
    },
  };
}
