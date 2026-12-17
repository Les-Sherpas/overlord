/**
 * The texts overlordd writes for the settings page (a row's label, note, part and options, a section's heading and
 * lead), in the panel's language. overlordd writes them in English; a French panel asks it for them with the
 * vocabulary's default terms (`crates/overlord/src/config/settings.rs`), so each one is a stable key of
 * `SERVER_TEXTS_FR`, whose French may say a term as `{t_<id>}` (one), `{t_<id>_many}`, `{T_<id>}` or `{T_<id>_many}`
 * (capitalised), the id's `.` and `-` as `_`: the workspace's own word when it stored one, else the French default.
 * A text with no French entry (a Vigie row, a runtime fact) reads as overlordd wrote it.
 */
import type { SettingRow, Settings } from "@overlord/api/client/types.gen";
import type { Vocab } from "@overlord/api/vocab";
import { word } from "../vocab";
import { currentLanguage } from "./language";
import { format, type Params } from "./messages";
import { SERVER_TEXTS_FR } from "./serverTexts.fr";
import { VOCAB_FR } from "./vocabFr";

/**
 * Every term as `{t_<id>}` parameters: its one, many and capitalised forms, the workspace's word when `vocab` has it,
 * else the French default (no snapshot read yet still says every term).
 */
export function termParams(vocab: Vocab): Params {
  const params: Record<string, string> = {};
  for (const id of Object.keys(VOCAB_FR)) {
    const slug = id.replaceAll(/[.-]/gu, "_");
    params[`t_${slug}`] = word(vocab, id);
    params[`t_${slug}_many`] = word(vocab, id, { many: true });
    params[`T_${slug}`] = word(vocab, id, { sentence: true });
    params[`T_${slug}_many`] = word(vocab, id, { many: true, sentence: true });
  }
  return params;
}

/** `text`, a settings text overlordd wrote, in the panel's language. */
export function serverText(text: string, vocab: Vocab): string {
  if (currentLanguage() === "en") {
    return text;
  }
  const french = SERVER_TEXTS_FR[text];
  return french === undefined ? text : format(french, termParams(vocab));
}

type SettingsData = Settings;

/** `data`, the settings page as overlordd wrote it, with every text it carries in the panel's language. */
export function translateSettings(data: SettingsData, vocab: Vocab): SettingsData {
  if (currentLanguage() === "en") {
    return data;
  }
  const say = (text: string) => serverText(text, vocab);
  return {
    rows: data.rows.map((row) => ({
      ...row,
      control: translateControl(row.control, say),
      label: say(row.label),
      note: say(row.note),
      ...(row.part === undefined ? {} : { part: say(row.part) }),
      ...(row.warning === undefined ? {} : { warning: say(row.warning) }),
    })),
    sections: data.sections.map((section) => ({
      ...section,
      lead: say(section.lead),
      title: say(section.title),
    })),
  };
}

function translateControl(control: SettingRow["control"], say: (text: string) => string) {
  if (control.k === "submenu") {
    return {
      ...control,
      options: control.options.map((o) => ({
        ...o,
        ...(o.description === undefined ? {} : { description: say(o.description) }),
        label: say(o.label),
      })),
    };
  }
  return control.k === "action" ? { ...control, label: say(control.label) } : control;
}
