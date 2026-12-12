/**
 * Settings' skills: every skill omp lists for a session, each with where it comes from, and a switch per skill (omp's
 * own setting, one at a time or all the shown ones). Adding skills is omp's: `npx skills add` into `~/.agents/skills`,
 * `omp plugin marketplace` and `omp skill install`. A change reaches the sessions started after it.
 */
import type { Skill } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  useDismissDroppedSkillEntries,
  useDroppedSkillEntries,
  useSetSkillsEnabled,
  useSkills,
} from "@overlord/api/settings/skills";
import { useContext, useState } from "react";
import { Announce } from "./announce";

/** The source filter's value for every skill; no marketplace name holds a `*`. */
export const ALL_SOURCES = "*";
/** The source filter's value for omp's built-in skills, which have no source. */
export const BUILT_IN_SKILLS = "*built-in";

/**
 * The skills shown: of the chosen source ([`ALL_SOURCES`]: any, [`BUILT_IN_SKILLS`]: omp's own), whose name,
 * description or source holds every word of `query`, whatever the case.
 */
export function shownSkills(
  skills: readonly Skill[],
  source: string,
  query: string,
): readonly Skill[] {
  const words = query
    .toLowerCase()
    .split(/\s+/u)
    .filter((w) => w !== "");
  return skills.filter((s) => {
    const builtIn = s.source === null || s.source === undefined;
    const inSource =
      source === ALL_SOURCES || (source === BUILT_IN_SKILLS ? builtIn : s.source === source);
    const text = `${s.name} ${s.description} ${s.source ?? ""}`.toLowerCase();
    return inSource && words.every((w) => text.includes(w));
  });
}

/** The names "All on" (`enabled`) or "All off" changes among `shown`: the skills not yet that way. */
export function toSwitch(shown: readonly Skill[], enabled: boolean): string[] {
  return shown.filter((s) => s.enabled !== enabled).map((s) => s.name);
}

/** What the announcer says once skills are turned on or off. */
export function switchedText(names: readonly string[], enabled: boolean): string {
  const what = names.length === 1 ? names[0] : `${names.length} skills`;
  return enabled
    ? `Turned on ${what}. Sessions started from now on load ${names.length === 1 ? "it" : "them"}.`
    : `Turned off ${what}. Sessions started from now on do without ${names.length === 1 ? "it" : "them"}.`;
}

/** The skills page's state: the list, its switch writes and the failure of the last one. */
export function useSkillsPage() {
  const announce = useContext(Announce);
  const [failure, setFailure] = useState<string | null>(null);
  const read = useSkills();
  const dropped = useDroppedSkillEntries();
  const dismiss = useDismissDroppedSkillEntries();
  const setEnabled = useSetSkillsEnabled({
    onFailed: (e) => setFailure(messageOf(e)),
    onSet: (names, enabled) => {
      setFailure(null);
      announce(switchedText(names, enabled));
    },
  });
  return {
    busy: setEnabled.isPending,
    dismissDropped: () => dismiss.mutate(),
    dropped: dropped.data?.entries ?? [],
    failure,
    readError: read.error === null ? null : messageOf(read.error),
    setEnabled: (names: string[], enabled: boolean) => {
      if (names.length > 0) {
        setEnabled.mutate({ enabled, names });
      }
    },
    skills: read.data?.skills,
  };
}
