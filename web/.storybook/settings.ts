import type { SettingRow } from "@overlord/api/client/types.gen";

/** A settings row as overlordd sends it, writable through a verb, with what a control story changes laid over. */
export function settingRow(
  over: Partial<SettingRow> & Pick<SettingRow, "id" | "label" | "control">,
): SettingRow {
  return {
    applies: "live",
    changed: false,
    note: "",
    section: "Merge",
    set: ["overlord", "settings", "set"],
    source: "default",
    tab: "merge",
    value: null,
    visible: true,
    ...over,
  };
}
