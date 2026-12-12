import { NO_VOCAB } from "@overlord/api/vocab";
import { useQuery } from "@tanstack/react-query";
import { vocabQuery, word } from "../vocab";

type WordOpts = NonNullable<Parameters<typeof word>[2]>;

/** The workspace's word for its tickets, from the snapshot the shell polls: this only reads it, never asks itself. */
export function useTicketWord(project: string, opts: WordOpts): string {
  const vocab = useQuery({ ...vocabQuery(project), enabled: false }).data;
  return word(vocab ?? NO_VOCAB, "ticket", opts);
}
