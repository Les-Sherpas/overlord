import type { StringStore } from "../stringStore";

/**
 * How far back the user loaded each conversation with "Load earlier messages", so a remount, a switch to another session
 * and back, or a reload draws that much again and no more. A depth is the `above` of the oldest page the user loaded:
 * lines of the session file above it, counted from the top, so the file growing at its end does not move it.
 */
export type TranscriptDepths = {
  /** The depth the user loaded the conversation `session` of `project` to; null when they never loaded earlier. */
  readonly depth: (project: string, session: string) => number | null;
  /** The user loaded a page starting `above` lines into the file: kept when deeper than the depth held. */
  readonly keep: (project: string, session: string, above: number) => void;
  /** The conversation was replaced (a new one started): its depth no longer means anything. */
  readonly forget: (project: string, session: string) => void;
  /** Forgets this visit's depths, leaving what the string store holds: a test starts from a fresh page. */
  readonly clearVisit: () => void;
};

const KEY_PREFIX = "overlord.transcript-depth:";

function depthKey(project: string, session: string): string {
  return KEY_PREFIX + JSON.stringify([project, session]);
}

/** Depths kept in `store`; a store that refuses leaves the depths of this visit only. */
export function createTranscriptDepths(store: StringStore): TranscriptDepths {
  const visit = new Map<string, number | null>();
  const depthOf = (key: string): number | null => {
    if (!visit.has(key)) {
      const raw = store.read(key);
      visit.set(key, raw !== null && /^\d+$/.test(raw) ? Number(raw) : null);
    }
    return visit.get(key) ?? null;
  };
  return {
    clearVisit: () => visit.clear(),
    depth: (project, session) => depthOf(depthKey(project, session)),
    forget: (project, session) => {
      const key = depthKey(project, session);
      visit.set(key, null);
      store.write(key, null);
    },
    keep: (project, session, above) => {
      const key = depthKey(project, session);
      const held = depthOf(key);
      if (held === null || above < held) {
        visit.set(key, above);
        store.write(key, String(above));
      }
    },
  };
}
