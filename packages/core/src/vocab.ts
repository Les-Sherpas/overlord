import { snapshotQuery } from "@overlord/api/snapshot";
import type { Vocab } from "@overlord/api/vocab";
import { queryOptions } from "@tanstack/react-query";
import { capitalise } from "./text";

type WordOpts = { readonly many?: boolean; readonly count?: number; readonly sentence?: boolean };

/** `vocab.rs`'s default words for the terms whose id is not their word (a hyphen where the word has a space, `ticket`). */
const SPELLED: Vocab = {
  "alert.no-turn": { many: "never started", one: "never started" },
  "alert.pane-gone": { many: "pane gone", one: "pane gone" },
  "main-session": { many: "main sessions", one: "main session" },
  "special-roles": { many: "roles & jobs", one: "role & job" },
  ticket: { many: "tasks", one: "task" },
  "ticket-project": { many: "projects", one: "project" },
};

/**
 * One term as the workspace says it (`crates/overlord/src/vocab.rs`'s `word`): its singular, or its plural with `many` (or a
 * `count` other than 1), its first letter up with `sentence`. A term the snapshot lacks reads as `vocab.rs`'s default for
 * a multi-word term, else as its id's last part.
 */
export function word(v: Vocab, id: string, opts: WordOpts = {}): string {
  const term = v[id] ??
    SPELLED[id] ?? { many: `${id.split(".").at(-1) ?? id}s`, one: id.split(".").at(-1) ?? id };
  const many = opts.many ?? (opts.count !== undefined && opts.count !== 1);
  const text = many ? term.many : term.one;
  return opts.sentence ? capitalise(text) : text;
}

/** A state as the vocabulary says it (`state.<kind>.<state>`), or the state itself when it has no term. */
export function stateWord(v: Vocab, kind: "ticket" | "live" | "todo", state: string): string {
  return v[`state.${kind}.${state}`]?.one ?? state;
}

/** The workspace's words alone, from the snapshot under its key: only the `vocab` part is selected. */
export function vocabQuery(project: string) {
  return queryOptions({ ...snapshotQuery(project), select: (snapshot) => snapshot.vocab });
}
