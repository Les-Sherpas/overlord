import { snapshotQuery } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { queryOptions } from "@tanstack/react-query";
import { currentLanguage } from "./i18n/language";
import { VOCAB_FR } from "./i18n/vocabFr";
import { capitalise } from "./text";

type WordOpts = { readonly many?: boolean; readonly count?: number; readonly sentence?: boolean };

/** `vocab.rs`'s default words for the terms whose id is not their word (a hyphen where the word has a space, `ticket`). */
const SPELLED: Vocab = {
  "alert.no-turn": { many: "never started", one: "never started" }, // i18n-ignore: vocab.rs's English default word, the term itself
  "alert.pane-gone": { many: "pane gone", one: "pane gone" }, // i18n-ignore: vocab.rs's English default word, the term itself
  "main-session": { many: "main sessions", one: "main session" }, // i18n-ignore: vocab.rs's English default word, the term itself
  "special-roles": { many: "roles & jobs", one: "role & job" }, // i18n-ignore: vocab.rs's English default word, the term itself
  ticket: { many: "tasks", one: "task" }, // i18n-ignore: vocab.rs's English default word, the term itself
};

/** The default words of a term the snapshot lacks, in the panel's language. */
function fallback(id: string): Vocab[string] {
  const french = currentLanguage() === "fr" ? VOCAB_FR[id] : undefined;
  if (french !== undefined) {
    const [one = id, many = `${one}s`] = french.split("|");
    return { many, one };
  }
  const last = id.split(".").at(-1) ?? id;
  return SPELLED[id] ?? { many: `${last}s`, one: last };
}

/**
 * One term as the workspace says it (`crates/overlord/src/vocab.rs`'s `word`): its singular, or its plural with `many` (or a
 * `count` other than 1), its first letter up with `sentence`. A term the snapshot lacks reads as `vocab.rs`'s default for
 * a multi-word term, else as its id's last part.
 */
export function word(v: Vocab, id: string, opts: WordOpts = {}): string {
  const term = v[id] ?? fallback(id);
  const many = opts.many ?? (opts.count !== undefined && opts.count !== 1);
  const text = many ? term.many : term.one;
  return opts.sentence ? capitalise(text) : text;
}

/** A state as the vocabulary says it (`state.<kind>.<state>`), or the state itself when it has no term. */
export function stateWord(v: Vocab, kind: "ticket" | "live" | "todo", state: string): string {
  const id = `state.${kind}.${state}`;
  return v[id]?.one ?? (currentLanguage() === "fr" && id in VOCAB_FR ? word(v, id) : state);
}

/** The workspace's words alone, from the snapshot under its key: only the `vocab` part is selected. */
export function vocabQuery(project: string) {
  return queryOptions({ ...snapshotQuery(project), select: (snapshot) => snapshot.vocab });
}
