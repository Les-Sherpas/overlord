import { sessionModelsQuery } from "@overlord/api/chat/query";
import { useSwitchModel } from "@overlord/api/chat/writes";
import type { GetApiSessionsByIdModelsResponse, ModelBody } from "@overlord/api/client/types.gen";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { z } from "zod";
import { nextHighlight } from "./highlight";

/** An OMP `get_model_picker` row. A quick role has `role` and may have an explicit effort, but has no slider. */
const zRows = z.array(
  z.looseObject({
    provider: z.string(),
    id: z.string(),
    name: z.string(),
    roles: z
      .array(z.looseObject({ role: z.string(), label: z.string(), auto: z.boolean().optional() }))
      .optional(),
    thinking: z.array(z.string()).optional(),
    thinkingLevel: z.string().optional(),
    overContext: z.boolean().optional(),
    current: z.boolean().optional(),
    role: z.string().optional(),
  }),
);
export type ModelRow = z.infer<typeof zRows>[number];

const NO_ROWS: readonly ModelRow[] = [];
const NO_LEVELS: readonly string[] = [];

/** Validate as one list so malformed rows cannot shift the Recent boundary. */
function pickerRows(data: GetApiSessionsByIdModelsResponse) {
  return { ...data, rows: zRows.parse(data.rows) };
}

function sameChoice(a: ModelRow, b: ModelRow): boolean {
  return (
    a.provider === b.provider &&
    a.id === b.id &&
    a.role === b.role &&
    (a.role === undefined || a.thinkingLevel === b.thinkingLevel)
  );
}

function bodyOf(row: ModelRow, chosenLevel: string | null | undefined): ModelBody {
  // A level on a regular row is a preview. Null is an explicit reset via OMP's wire value, not a catalog option.
  const level =
    chosenLevel === null
      ? "inherit"
      : (chosenLevel ?? (row.role === undefined ? undefined : row.thinkingLevel));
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
  const [draft, setDraft] = useState<{ row: ModelRow; level?: string | null }>();
  const picker = useQuery({
    enabled: open && !disabled,
    ...sessionModelsQuery({ path: { id: session }, query: { project, query } }),
    refetchOnWindowFocus: false,
    select: pickerRows,
  });
  // A cached quick role can point to an old model or effort. Wait for this open/query's answer before allowing a pick.
  const data =
    open && !disabled && picker.isSuccess && picker.fetchStatus === "idle"
      ? picker.data
      : undefined;
  const rows = data?.rows ?? NO_ROWS;
  // Refetches may reorder rows or remove a choice; never substitute the first result for the draft.
  const at = draft === undefined ? 0 : rows.findIndex((row) => sameChoice(row, draft.row));
  const row = rows[at];
  const levels = row && (row.role === undefined ? (row.thinking ?? NO_LEVELS) : NO_LEVELS);
  const chosenLevel = draft?.level;
  const removedChoice = data !== undefined && at === -1;
  const removedEffort =
    row !== undefined && typeof chosenLevel === "string" && !levels?.includes(chosenLevel);
  const preview = row?.thinkingLevel;
  const switchModel = useSwitchModel(session, project, () => {
    setDraft(undefined);
    if (open) {
      onOpenChange(false);
    }
  });
  const pending = switchModel.isPending;

  const stageAt = (index: number, picked = false) => {
    const next = rows[index];
    if (!pending && next !== undefined && (index !== at || (picked && draft === undefined))) {
      setDraft({ row: next });
    }
  };

  return {
    at,
    row,
    pickedLevel:
      chosenLevel === undefined
        ? preview !== undefined && levels?.includes(preview)
          ? preview
          : null
        : chosenLevel,
    levels,
    listError: picker.error,
    loaded: data !== undefined,
    switchError: switchModel.error,
    pending,
    removedChoice,
    removedEffort,
    explicitEffort: typeof chosenLevel === "string",
    clearEffort: () => {
      if (row !== undefined && !pending && typeof chosenLevel === "string") {
        setDraft({ row, level: null });
      }
    },
    chooseLevel: (level: string | null) => {
      if (row !== undefined && !pending && level !== null && levels?.includes(level)) {
        setDraft({ row, level });
      }
    },
    pickHighlighted: () => {
      if (row === undefined || pending || removedEffort) {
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
    stage: (next: ModelRow) => stageAt(rows.indexOf(next), true),
    moveHighlight: (step: 1 | -1) =>
      stageAt(
        at === -1 ? (step === 1 ? 0 : rows.length - 1) : nextHighlight(at, step, rows.length),
      ),
    changeOpen: (next: boolean) => {
      if (next && !pending) {
        switchModel.reset();
      }
      setDraft(undefined);
      onOpenChange(next);
    },
    changeQuery: (next: string) => {
      if (pending) {
        return;
      }
      setDraft(undefined);
      switchModel.reset();
      onQueryChange(next);
    },
  };
}
