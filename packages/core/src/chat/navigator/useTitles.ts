import { titlesQuery } from "@overlord/api/chat/titles";
import { useQuery } from "@tanstack/react-query";
import { useMemo, useRef } from "react";
import type { TitleRef } from "./entries";

/** The most refs one request carries: overlordd refuses more (`TitlesBody`'s `maxItems` in `api/schema.rs`). */
const TITLES_MAX = 4000;

/** A title's id: the role and the entry key, as the map below and the server's answer pair them. */
export function titleId(ref: TitleRef): string {
  return `${ref.role}|${ref.key}`;
}

/**
 * The model-written titles overlordd keeps for `refs` (`POST /sessions/{id}/titles`), by `titleId`: asked once per new
 * message, then again each time the change stream's `titles:<session>` says a batch of them ended. A request carries
 * only the refs not titled yet, the newest `TITLES_MAX` of them, so a long session never outgrows what overlordd takes nor sends its whole history
 * again on each message; the older ones left over are asked with the next message. Every title read stays in the map,
 * so a new message never makes the older ones fall back to their heuristic title while the next answer arrives. Off
 * (`enabled` false, or the workspace turned model titles off), the map stays empty and the navigator keeps its own
 * titles.
 */
export function useTitles(
  session: string,
  project: string,
  refs: readonly TitleRef[],
  enabled: boolean,
): ReadonlyMap<string, string> {
  const kept = useRef(new Map<string, string>());
  const scope = useRef(`${session}\n${project}`);
  if (scope.current !== `${session}\n${project}`) {
    scope.current = `${session}\n${project}`;
    kept.current = new Map();
  }
  // Chosen when the refs change, not when an answer lands: the titles still being written are asked again on the same
  // list when the stream says so, and an answer never starts a request of its own.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `session` and `project` scope `kept`, which the body reads.
  const asked = useMemo(() => {
    const untitled = refs.filter((r) => !kept.current.has(titleId(r)));
    return untitled.slice(Math.max(0, untitled.length - TITLES_MAX));
  }, [refs, session, project]);
  const ids = useMemo(() => asked.map(titleId).join("\n"), [asked]);
  const { data } = useQuery(
    titlesQuery(session, project, { ids, items: asked }, enabled && asked.length > 0),
  );
  return useMemo(() => {
    if (data === undefined || !data.enabled || data.titles.length === 0) {
      return kept.current;
    }
    const next = new Map(kept.current);
    for (const t of data.titles) {
      next.set(`${t.role}|${t.key}`, t.title);
    }
    kept.current = next;
    return next;
  }, [data]);
}
