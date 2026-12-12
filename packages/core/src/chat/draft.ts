/**
 * What a chat's composer holds before Send, kept per conversation so leaving the page and coming back — or a reload —
 * finds it as it was. A draft is dropped only when it empties: sending clears the box, the attachments and the cited
 * excerpts, which saves an empty draft, which forgets the entry.
 *
 * Two layers: the memory layer holds the whole draft for this visit (images as their blobs, excerpts as cited); the
 * store layer (`StringStore`, the browser's localStorage) holds what survives a reload: the text, the caret, the chips
 * and the files already uploaded to the host. Images and excerpts are too large or too tied to the page to persist,
 * except across the one reload an upgrade asks for: `carry` writes them to the tab's own store just before it, and
 * `restoreCarried` takes them back on the next page.
 */

import { z } from "zod";
import { parseStoredList } from "../storedValues";
import type { StringStore } from "../stringStore";
import type { RefRange } from "./chips";
import { type Citation, type CitationSource, type PendingCitation, toPending } from "./cite";
import type { AttachedFile } from "./files";

export type Draft = {
  readonly text: string;
  readonly caret: number;
  /** The chips in `text`. */
  readonly refs: readonly RefRange[];
  /** Files stored on the host (`path` set); one still uploading is not part of a draft. */
  readonly files: readonly AttachedFile[];
  /** The bytes of each attached image, in order; they are encoded again when the draft comes back. */
  readonly images: readonly Blob[];
  readonly cited: readonly PendingCitation[];
};

export type DraftStore = {
  /** The draft of conversation `key`, from this visit or the last one; null when there is none. */
  readonly load: (key: string) => Draft | null;
  /** Keeps `draft` as the conversation's draft; an empty one forgets it. */
  readonly save: (key: string, draft: Draft) => void;
  readonly forget: (key: string) => void;
  /** Forgets every draft, this visit's and the string store's: signing out leaves no text on a shared browser. */
  readonly clearAll: () => void;
  /** Forgets this visit's drafts, leaving what the string store holds: a test starts from a fresh page. */
  readonly clearVisit: () => void;
  /** Whether this visit holds a draft with images or excerpts, which the string store does not keep. */
  readonly unkept: () => boolean;
  /**
   * Writes the images and excerpts of this visit's drafts into `tab` (a store that lives as long as the tab, the
   * browser's sessionStorage) for the next page's `restoreCarried`; false when `tab` refused them.
   */
  readonly carry: (tab: StringStore) => Promise<boolean>;
  /** Takes back what the page before carried in `tab`, once: each draft gets its images and excerpts again. */
  readonly restoreCarried: (tab: StringStore) => void;
};

/** Where `carry` writes in the tab's store. */
const CARRY_KEY = "overlord.composer-carry";

const EMPTY_DRAFT: Draft = { caret: 0, cited: [], files: [], images: [], refs: [], text: "" };

const zCarried = z.array(
  z.object({
    cited: z.array(
      z.object({
        comment: z.string().optional(),
        excerpt: z.string(),
        queueKey: z.string().optional(),
        source: z.record(z.string(), z.unknown()),
      }),
    ),
    images: z.array(z.object({ data: z.string(), type: z.string() })),
    key: z.string(),
  }),
);

const KEY_PREFIX = "overlord.composer-draft:";
/** The keys of the drafts the string store holds, which a store cannot list itself. */
const INDEX_KEY = "overlord.composer-drafts";

/** The conversation `session` of `project`: one key per chat, so no draft reaches another chat. */
export function draftKey(project: string, session: string): string {
  return JSON.stringify([project, session]);
}

export function isEmptyDraft(draft: Draft): boolean {
  return (
    draft.text === "" &&
    draft.files.length === 0 &&
    draft.images.length === 0 &&
    draft.cited.length === 0
  );
}

const zChip = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("task"),
    task: z.object({ id: z.string(), slug: z.string(), title: z.string() }),
  }),
  z.object({ command: z.string(), kind: z.literal("skill"), name: z.string() }),
  z.object({ kind: z.literal("command"), name: z.string() }),
  z.object({ kind: z.literal("file"), path: z.string() }),
]);

/** What a store holds for a draft: `serializeDraft`'s output. */
const zStoredDraft = z.object({
  caret: z.number(),
  files: z.array(
    z.object({
      id: z.number(),
      name: z.string(),
      path: z.string(),
      size: z.number(),
      type: z.string(),
    }),
  ),
  refs: z.array(z.object({ chip: zChip, end: z.number(), start: z.number() })),
  text: z.string(),
});

/** The draft a store holds as `raw`; null when absent, unreadable, or not shaped like one (a stale version's). */
export function parseDraft(raw: string | null): Draft | null {
  let json: unknown;
  try {
    json = raw === null ? null : JSON.parse(raw);
  } catch {
    return null;
  }
  const parsed = zStoredDraft.safeParse(json);
  if (!parsed.success) {
    return null;
  }
  const { caret, files, refs, text } = parsed.data;
  const draft: Draft = {
    caret: Math.max(0, Math.min(caret, text.length)),
    cited: [],
    files,
    images: [],
    refs: refs.filter((r) => r.start >= 0 && r.start <= r.end && r.end <= text.length),
    text,
  };
  return isEmptyDraft(draft) ? null : draft;
}

/** What survives a reload of `draft`, as stored text. */
export function serializeDraft(draft: Draft): string {
  return JSON.stringify({
    caret: draft.caret,
    files: draft.files.filter((f) => f.path !== null),
    refs: draft.refs,
    text: draft.text,
  });
}

/** A draft store over `store`; a store that refuses leaves the drafts of this visit only. */
export function createDraftStore(store: StringStore): DraftStore {
  const visit = new Map<string, Draft>();
  const indexed = (): string[] => {
    const raw = store.read(INDEX_KEY);
    return parseStoredList(raw) ?? [];
  };
  const forget = (key: string) => {
    visit.delete(key);
    store.write(KEY_PREFIX + key, null);
    const keys = indexed();
    if (keys.includes(key)) {
      const rest = keys.filter((k) => k !== key);
      store.write(INDEX_KEY, rest.length === 0 ? null : JSON.stringify(rest));
    }
  };
  return {
    clearAll: () => {
      for (const key of indexed()) {
        store.write(KEY_PREFIX + key, null);
      }
      store.write(INDEX_KEY, null);
      visit.clear();
    },
    unkept: () => [...visit.values()].some((d) => d.images.length > 0 || d.cited.length > 0),
    carry: async (tab) => {
      const carried = await Promise.all(
        [...visit]
          .filter(([, d]) => d.images.length > 0 || d.cited.length > 0)
          .map(async ([key, d]) => ({
            cited: d.cited.map((c) => ({
              ...(c.comment === undefined ? {} : { comment: c.comment }),
              excerpt: c.excerpt,
              ...(c.queueKey === undefined ? {} : { queueKey: c.queueKey }),
              source: c.source,
            })),
            images: await Promise.all(
              d.images.map(async (blob) => {
                const bytes = new Uint8Array(await blob.arrayBuffer());
                let binary = "";
                for (const byte of bytes) {
                  binary += String.fromCharCode(byte);
                }
                return { data: btoa(binary), type: blob.type };
              }),
            ),
            key,
          })),
      );
      return tab.write(CARRY_KEY, JSON.stringify(carried));
    },
    restoreCarried: (tab) => {
      const raw = tab.read(CARRY_KEY);
      tab.write(CARRY_KEY, null);
      const parsed = zCarried.safeParse(raw === null ? null : JSON.parse(raw));
      if (!parsed.success) {
        return;
      }
      for (const entry of parsed.data) {
        const base =
          visit.get(entry.key) ?? parseDraft(store.read(KEY_PREFIX + entry.key)) ?? EMPTY_DRAFT;
        const images = entry.images.map((image) => {
          const binary = atob(image.data);
          const bytes = new Uint8Array(binary.length);
          for (let at = 0; at < binary.length; at += 1) {
            bytes[at] = binary.charCodeAt(at);
          }
          return new Blob([bytes], { type: image.type });
        });
        const cited: PendingCitation[] = entry.cited.map((c) => {
          const citation: Citation = {
            excerpt: c.excerpt,
            source: c.source as CitationSource,
            ...(c.comment === undefined ? {} : { comment: c.comment }),
          };
          const pending = toPending(citation);
          return c.queueKey === undefined ? pending : { ...pending, queueKey: c.queueKey };
        });
        visit.set(entry.key, { ...base, cited, images });
      }
    },
    clearVisit: () => visit.clear(),
    forget,
    load: (key) => {
      const kept = visit.get(key);
      if (kept !== undefined) {
        return kept;
      }
      const stored = parseDraft(store.read(KEY_PREFIX + key));
      if (stored !== null) {
        visit.set(key, stored);
      }
      return stored;
    },
    save: (key, draft) => {
      if (isEmptyDraft(draft)) {
        forget(key);
        return;
      }
      if (!visit.has(key)) {
        const keys = indexed();
        if (!keys.includes(key)) {
          store.write(INDEX_KEY, JSON.stringify([...keys, key]));
        }
      }
      visit.set(key, draft);
      store.write(KEY_PREFIX + key, serializeDraft(draft));
    },
  };
}
