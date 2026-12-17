import { sessionModelsQuery } from "@overlord/api/chat/query";
import { useSessionThinking, useSwitchModel } from "@overlord/api/chat/writes";
import type { GetApiSessionsByIdModelsResponse, ModelBody } from "@overlord/api/client/types.gen";
import { zModelBody } from "@overlord/api/client/zod.gen";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { z } from "zod";
import { chatText } from "./chat.i18n";
import { nextHighlight } from "./highlight";
import { parseEach } from "./parseEach";

const SHOWN = 50;

/** One row of the agent's model picker (`get_model_picker`); a quick-role row (`@` query) also names its `role`. */
const zRow = z.looseObject({
  provider: z.string(),
  id: z.string(),
  name: z.string().optional(),
  roles: z.array(z.looseObject({ label: z.string() })).optional(),
  thinkingLevel: z.string().optional(),
  overContext: z.boolean().optional(),
  current: z.boolean().optional(),
  role: z.string().optional(),
});
export type ModelRow = z.infer<typeof zRow>;

/** The rows that fit `zRow`, and how many main session as Recent; one stable function, so misfits log once per read. */
function pickerRows(data: GetApiSessionsByIdModelsResponse): {
  readonly rows: ModelRow[];
  readonly recent: number;
} {
  // i18n-ignore: log label
  return { recent: data.recent, rows: parseEach(data.rows, zRow, "model picker rows") };
}

/** What `POST /model` takes for a row: its model, at the thinking level the row says the session would run it. */
function bodyOf(row: ModelRow): ModelBody {
  const level = zModelBody.shape.thinkingLevel.safeParse(row.thinkingLevel).data;
  return level === undefined
    ? { modelId: row.id, provider: row.provider }
    : { modelId: row.id, provider: row.provider, thinkingLevel: level };
}

export function rowFacts(row: ModelRow): string {
  const roles = (row.roles ?? []).map((r) => r.label).filter((label) => label !== "");
  return [
    row.role === undefined ? undefined : `@${row.role}`,
    roles.length === 0 ? undefined : chatText("usedFor", { roles: roles.join(", ") }),
    row.thinkingLevel === undefined || row.thinkingLevel === ""
      ? undefined
      : chatText("thinkingFact", { level: row.thinkingLevel }),
    row.overContext === true ? chatText("tooSmall") : undefined,
  ]
    .filter((part): part is string => part !== undefined)
    .join(" · ");
}

type ModelPickerSettings = {
  readonly disabled: boolean;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** What is typed to search the models. */
  readonly query: string;
  readonly onQueryChange: (query: string) => void;
};

/**
 * The agent's model picker for one session: `GET /models?query=` as the query changes (while `open`), the Recent block
 * first, the highlighted row, and `POST /model` to switch the session to a row, which closes the picker.
 */
export function useModelPicker(
  session: string,
  project: string,
  { disabled, open, onOpenChange, onQueryChange, query }: ModelPickerSettings,
) {
  const [highlight, setHighlight] = useState(0);
  const listing = { path: { id: session }, query: { limit: SHOWN, project, query } };
  const picker = useQuery({
    enabled: open && !disabled,
    placeholderData: keepPreviousData,
    ...sessionModelsQuery(listing),
    select: pickerRows,
  });
  const rows = picker.data?.rows ?? [];
  const live = useSessionThinking(session, project, !disabled).data?.model ?? null;
  const recent = Math.min(picker.data?.recent ?? 0, rows.length);
  const at = Math.min(highlight, Math.max(rows.length - 1, 0));
  const switchModel = useSwitchModel(session, project, listing, () => onOpenChange(false));
  const pending = switchModel.isPending;

  /** Switches to `row`; a pick while a switch is in flight, by key or click, does nothing. */
  const pick = (row: ModelRow) => {
    if (!pending) {
      switchModel.mutate({ body: bodyOf(row), path: { id: session }, query: { project } });
    }
  };

  return {
    at,
    /** Why the models could not be read; null when they could. */
    listError: picker.error,
    /** The session's live model, when it reports one. */
    live,
    /** The models were read (an empty list is an answer). */
    loaded: picker.data !== undefined,
    /** Why the switch was refused; null when it was not. */
    switchError: switchModel.error,
    pending,
    pick,
    /** Picks the highlighted row. */
    pickHighlighted: () => {
      const row = rows[at];
      if (row !== undefined) {
        pick(row);
      }
    },
    /** How many rows, from the first, are the Recent block. */
    recent,
    rows,
    /** The highlight one row down (`1`) or up (`-1`), wrapping. */
    moveHighlight: (step: 1 | -1) => setHighlight(nextHighlight(at, step, rows.length)),
    /** The picker opened or closed: a closed one forgets its last switch's failure and its highlight. */
    changeOpen: (next: boolean) => {
      switchModel.reset();
      setHighlight(0);
      onOpenChange(next);
    },
    changeQuery: (next: string) => {
      setHighlight(0);
      onQueryChange(next);
    },
  };
}
