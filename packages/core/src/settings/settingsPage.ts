import type { Settings } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useRoles } from "@overlord/api/prompts/roles";
import { settingsQuery } from "@overlord/api/settings/query";
import { NO_VOCAB } from "@overlord/api/vocab";
import { useQuery } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { useLanguage } from "../i18n/language";
import { translateSettings } from "../i18n/serverText";
import { vocabQuery } from "../vocab";
import { rowsVocab } from "./rows";
import { searchSettings } from "./search";
import {
  CHANGED,
  changedRows,
  currentSectionId,
  matchSentence,
  paneHeading,
  paneIds,
  sectionId,
  settingsSections,
} from "./sections";

/**
 * The page's own state next to the URL's: the search field is the page's own, so a URL that lags never overwrites a
 * keystroke, and the section picked shows at once, the URL catching up after (a section the URL brings, Back or a link,
 * comes in). The search reaches the URL once typing has rested `settleMs`.
 */
export function useSettingsLocation({
  section,
  query,
  onSection,
  onQuery,
  settleMs,
}: {
  readonly section: string;
  readonly query: string;
  readonly onSection: (id: string) => void;
  readonly onQuery: (q: string) => void;
  readonly settleMs: number;
}) {
  const [typed, setTyped] = useState(query);
  const [picked, setPicked] = useState(section);
  const [urlSection, setUrlSection] = useState(section);
  if (section !== urlSection) {
    setUrlSection(section);
    setPicked(section);
  }
  const typing = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(typing.current), []);
  return {
    clearQuery: () => {
      clearTimeout(typing.current);
      setTyped("");
      onQuery("");
    },
    pick: (id: string) => {
      setPicked(id);
      onSection(id);
    },
    picked,
    setQuery: (q: string) => {
      setTyped(q);
      clearTimeout(typing.current);
      typing.current = setTimeout(() => onQuery(q), settleMs);
    },
    typed,
  };
}

/** The part of a key event the search field's keys read. */
export type SearchKeyEvent = { readonly key: string; readonly preventDefault: () => void };

/**
 * The page's search and the row it reveals: `found` while `typed` searches, `said` its one-sentence count. `openAt`
 * opens a section at a row: once that section shows, `reveal` is called with it (the view opens the row's fold and
 * focuses its control). Enter in the search opens the first result so; Escape clears it.
 */
function useSettingsSearch({
  data,
  typed,
  current,
  clearQuery,
  onSection,
  reveal,
}: {
  readonly data: Settings | undefined;
  readonly typed: string;
  readonly current: string | null;
  readonly clearQuery: () => void;
  readonly onSection: (id: string) => void;
  readonly reveal: (section: string, row: string) => void;
}) {
  const [target, setTarget] = useState<{ readonly section: string; readonly row: string } | null>(
    null,
  );
  const searching = typed.trim() !== "";
  const found = useMemo(
    () =>
      data === undefined || !searching ? null : searchSettings(data.sections, data.rows, typed),
    [data, typed, searching],
  );
  useEffect(() => {
    if (target === null || target.section !== current || searching) {
      return;
    }
    setTarget(null);
    reveal(target.section, target.row);
  }, [target, current, searching, reveal]);
  const openAt = (section: string, row: string) => {
    clearQuery();
    onSection(section);
    setTarget({ row, section });
  };
  const onSearchKey = (e: SearchKeyEvent) => {
    if (e.key === "Escape" && typed !== "") {
      e.preventDefault();
      clearQuery();
      return;
    }
    const first = e.key === "Enter" ? found?.groups[0]?.rows[0] : undefined;
    if (first !== undefined) {
      e.preventDefault();
      openAt(sectionId(first.section), first.id);
    }
  };
  return {
    found,
    onSearchKey,
    openAt,
    said: found === null ? "" : matchSentence(found.total, typed),
    searching,
  };
}

/**
 * The main session's model (what a new main session starts on, `GET /api/roles`) and the workspace's words, for a
 * model row that inherits the main session's to name it in them.
 */
function useMainModel(project: string, data: Settings | undefined) {
  const roles = useRoles(project);
  const main = roles.data?.roles.find((r) => r.role === "lead")?.model.startsOn ?? "";
  return useMemo(() => ({ main, vocab: rowsVocab(data?.rows ?? []) }), [main, data]);
}

/**
 * The settings page: its read, its sections and the rows differing from their default, the pane shown (`current`: the
 * section asked for, else on a wide screen the first), the search over them and what the heading says. `phone`: the
 * list and a section are two screens, so `screen` names the one shown (`""` the list; null off a phone).
 */
export function useSettingsPage({
  project,
  section,
  typed,
  phone,
  clearQuery,
  onSection,
  reveal,
}: {
  readonly project: string;
  readonly section: string;
  readonly typed: string;
  readonly phone: boolean;
  readonly clearQuery: () => void;
  readonly onSection: (id: string) => void;
  readonly reveal: (section: string, row: string) => void;
}) {
  const settings = useQuery(settingsQuery(project));
  const language = useLanguage();
  // Only a French page needs the words: it puts the workspace's terms back into overlordd's texts.
  const vocab = useQuery({ ...vocabQuery(project), enabled: language === "fr" }).data ?? NO_VOCAB;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a text is read in the current language, so a change of it redoes the page's texts.
  const data = useMemo(
    () => (settings.data === undefined ? undefined : translateSettings(settings.data, vocab)),
    [settings.data, vocab, language],
  );
  const sections = useMemo(() => (data === undefined ? [] : settingsSections(data)), [data]);
  const changed = useMemo(() => (data === undefined ? [] : changedRows(data)), [data]);
  const ids = paneIds(sections, changed.length > 0 || section === CHANGED);
  const wanted = currentSectionId(section);
  let current: string | null = ids.has(wanted) ? wanted : null;
  if (current === null && !phone) {
    current = sections[0]?.id ?? null;
  }
  const search = useSettingsSearch({ clearQuery, current, data, onSection, reveal, typed });
  const { found, said, searching } = search;
  const mainModel = useMainModel(project, data);
  return {
    ...search,
    back: () => {
      clearQuery();
      onSection("");
    },
    changed,
    current,
    data,
    error: settings.isError ? messageOf(settings.error) : null,
    mainModel,
    pane: paneHeading({ current, found, said, searching, sections, typed }),
    pick: (id: string) => {
      if (searching) {
        clearQuery();
      }
      onSection(id);
    },
    retry: () => void settings.refetch(),
    // A phone shows one screen: the list (its search on top, the results under it while one runs), or one section.
    listing: !phone || current === null,
    screen: phone ? (current ?? "") : null,
    sections,
    showPane: !phone || current !== null || searching,
  };
}
