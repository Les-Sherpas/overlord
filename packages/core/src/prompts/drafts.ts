/**
 * Unsaved text of Settings → Roles, kept above the views that type it: a part's block, a rule or a new rule stays as
 * typed when its editor closes with a role switch (each role draws its own stack) or a move to a shared part's page,
 * and comes back when that part is opened again, from either place. Keyed by part and field, so one part has one draft
 * per field however many roles read it.
 */
import { createContext, useCallback, useContext, useMemo, useState } from "react";

/** The fields of a part a draft is kept for: a block, a rule by id, the rule being added. */
export type DraftField = `block:${string}` | `rule:${string}` | "newRule";

/** The drafts of one Roles section, by part then field. */
export type DraftStore = {
  readonly get: (part: string, field: DraftField) => unknown;
  /** `undefined` drops the field's draft. */
  readonly set: (part: string, field: DraftField, value: unknown) => void;
  /** Whether any field of `part` holds a draft. */
  readonly holds: (part: string) => boolean;
  /** Every draft of part `from` now part `to`'s: a fork's copy takes the drafts typed over its source. */
  readonly move: (from: string, to: string) => void;
  /** Drops every draft of part `part`: a deleted part leaves none for a later part of its id. */
  readonly drop: (part: string) => void;
};

type Drafts = ReadonlyMap<string, ReadonlyMap<DraftField, unknown>>;

/** A store of drafts living as long as the component that holds it. */
export function useDraftStore(): DraftStore {
  const [drafts, setDrafts] = useState<Drafts>(new Map());
  const set = useCallback((part: string, field: DraftField, value: unknown) => {
    setDrafts((was) => {
      const fields = new Map(was.get(part));
      if (value === undefined) {
        fields.delete(field);
      } else {
        fields.set(field, value);
      }
      const next = new Map(was);
      if (fields.size === 0) {
        next.delete(part);
      } else {
        next.set(part, fields);
      }
      return next;
    });
  }, []);
  const move = useCallback((from: string, to: string) => {
    setDrafts((was) => {
      const fields = was.get(from);
      if (fields === undefined) {
        return was;
      }
      const next = new Map(was);
      next.delete(from);
      next.set(to, fields);
      return next;
    });
  }, []);
  const drop = useCallback((part: string) => {
    setDrafts((was) => {
      if (!was.has(part)) {
        return was;
      }
      const next = new Map(was);
      next.delete(part);
      return next;
    });
  }, []);
  return useMemo(
    () => ({
      drop,
      get: (part, field) => drafts.get(part)?.get(field),
      holds: (part) => drafts.has(part),
      move,
      set,
    }),
    [drafts, drop, move, set],
  );
}

/** The drafts of the Roles section around a part's editor; null outside one, where each editor keeps its own. */
export const DraftsContext = createContext<DraftStore | null>(null);

/**
 * Field `field` of part `part`'s draft and its setter (null drops it): the Roles section's when one holds the
 * editor, else the editor's own state. `T` is what the field holds: a block's text, a rule draft, a new rule.
 */
export function useDraft<T>(
  part: string,
  field: DraftField,
): [T | null, (value: T | null) => void] {
  const store = useContext(DraftsContext);
  const [own, setOwn] = useState<T | null>(null);
  const setShared = useCallback(
    (value: T | null) => store?.set(part, field, value ?? undefined),
    [store, part, field],
  );
  if (store === null) {
    return [own, setOwn];
  }
  return [(store.get(part, field) as T | undefined) ?? null, setShared];
}
