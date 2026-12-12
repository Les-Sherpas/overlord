import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { stateWord } from "../vocab";
import type { Suggestion } from "./suggestion";
import { matchSubjects } from "./tasks";

/**
 * The `$` completion's rows for the ticket typed so far (`query`; null when no `$` word is being typed): every ticket
 * of the workspace from the snapshot the Sessions panel reads, done ones included, ranked by `matchSubjects`. Choosing one
 * puts the ticket's reference in the composer.
 */
export function useTaskMention(project: string, query: string | null): readonly Suggestion[] {
  const panel = useQuery({
    ...snapshotQuery(project),
    enabled: query !== null,
    select: (snapshot) => ({ subjects: snapshot.table.subjects, vocab: snapshot.vocab }),
  });
  if (query === null || panel.data === undefined) {
    return [];
  }
  const { subjects, vocab } = panel.data;
  return matchSubjects(subjects, query).map((s) => ({
    detail: `${s.title} · ${stateWord(vocab, "ticket", s.closed === null ? "open" : "done")}`,
    insert: "",
    key: s.id,
    label: s.id,
    chip: { kind: "task", task: { id: s.id, slug: s.slug, title: s.title } },
  }));
}
