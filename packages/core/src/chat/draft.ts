/**
 * What a chat's composer holds before Send, kept per conversation so leaving the page and coming back — or a reload —
 * finds it as it was. A draft is dropped only when it empties: sending clears the box, the attachments and the cited
 * excerpts, which saves an empty draft, which forgets the entry.
 *
 * Memory holds the whole draft. The local store keeps text, caret, chips and files already on the host. An upgrade
 * reload also carries the images, excerpts and any changes the local store refused, just for the next page.
 */

import { z } from "zod";
import { parseStoredList } from "../storedValues";
import type { StringStore } from "../stringStore";
import type { RefRange } from "./chips";
import { type PendingCitation, toPending } from "./cite";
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
  /** Whether anything in this visit would be lost if the page were reloaded without carrying it. */
  readonly unkept: () => boolean;
  /**
   * A snapshot for the next page. Legacy readers carry images and citations but require a durable nonempty base.
   * Null if the requested format cannot keep the current drafts or a draft changed during encoding.
   */
  readonly carry: (format?: "current" | "legacy") => Promise<readonly CarriedDraft[] | null>;
  /** Restores the validated parts of a snapshot resolved by the caller. */
  readonly restoreCarried: (value: unknown) => void;
};

const EMPTY_DRAFT: Draft = { caret: 0, cited: [], files: [], images: [], refs: [], text: "" };

const zCarriedImage = z.object({ data: z.base64(), type: z.string() });
type CarriedImage = z.infer<typeof zCarriedImage>;
type CarriedDraft = {
  /** Omitted when the next reader already has the base or needs none; null when deletion was refused. */
  readonly base?: string | null;
  readonly cited: readonly Omit<PendingCitation, "id">[];
  readonly images: readonly CarriedImage[];
  readonly key: string;
};

const zCarried = z.object({
  base: z.string().nullable().optional(),
  cited: z.array(z.unknown()),
  images: z.array(z.unknown()),
  key: z.string(),
});

const zCarriedCitation = z.object({
  comment: z.string().optional(),
  excerpt: z.string(),
  queueKey: z.string().optional(),
  source: z.union([
    z.object({
      file: z.string(),
      id: z.string(),
      kind: z.literal("artifact"),
      selector: z.string(),
      title: z.string(),
    }),
    z.object({ kind: z.literal("item"), ref: z.string(), what: z.string() }),
    z.object({
      at: z.number().nullable(),
      author: z.string(),
      key: z.string().nullable(),
      kind: z.never().optional(),
    }),
  ]),
});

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

function readDraft(raw: string | null): Draft | null {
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
  return {
    caret: Math.max(0, Math.min(caret, text.length)),
    cited: [],
    files,
    images: [],
    refs: refs.filter((r) => r.start >= 0 && r.start <= r.end && r.end <= text.length),
    text,
  };
}

/** The draft a store holds as `raw`; null when absent, empty or unreadable. */
export function parseDraft(raw: string | null): Draft | null {
  const draft = readDraft(raw);
  return draft === null || isEmptyDraft(draft) ? null : draft;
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

async function encodeImage(blob: Blob): Promise<CarriedImage> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let binary = "";
  for (const byte of bytes) {
    binary += String.fromCharCode(byte);
  }
  return { data: btoa(binary), type: blob.type };
}

function carriedImages(values: readonly unknown[]): Blob[] {
  return values.flatMap((value) => {
    const image = zCarriedImage.safeParse(value);
    if (!image.success) {
      return [];
    }
    const binary = atob(image.data.data);
    const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
    return [new Blob([bytes], { type: image.data.type })];
  });
}

function carriedCitations(values: readonly unknown[]): PendingCitation[] {
  return values.flatMap((value) => {
    const parsed = zCarriedCitation.safeParse(value);
    if (!parsed.success) {
      return [];
    }
    const { comment, excerpt, queueKey, source } = parsed.data;
    const pending = toPending({ excerpt, source, ...(comment === undefined ? {} : { comment }) });
    return [queueKey === undefined ? pending : { ...pending, queueKey }];
  });
}

type VisitEntry = {
  readonly draft: Draft | null;
  /** Whether the durable base matches this draft, is older, or is not known to exist. */
  readonly base: "saved" | "stale" | "absent";
};

function needsCarry({ draft, base }: VisitEntry): boolean {
  return (
    base !== "saved" || (draft !== null && (draft.images.length > 0 || draft.cited.length > 0))
  );
}

function emptyLocalBase({ draft, base }: VisitEntry): boolean {
  return (
    base === "absent" &&
    draft !== null &&
    draft.text === "" &&
    draft.refs.length === 0 &&
    !draft.files.some((file) => file.path !== null)
  );
}

async function carryDraft(key: string, entry: VisitEntry, legacy: boolean): Promise<CarriedDraft> {
  const { draft, base } = entry;
  const cited = draft?.cited.map(({ id: _id, ...citation }) => citation) ?? [];
  const images = draft === null ? [] : await Promise.all(draft.images.map(encodeImage));
  return {
    cited,
    images,
    key,
    ...(base === "saved" || (legacy && emptyLocalBase(entry))
      ? {}
      : { base: draft === null ? null : serializeDraft(draft) }),
  };
}

/** A draft store over `store`; a refusal keeps the changes in this visit until they can be carried. */
export function createDraftStore(store: StringStore): DraftStore {
  const visit = new Map<string, VisitEntry>();
  let revision = 0;

  const indexed = (): string[] => parseStoredList(store.read(INDEX_KEY)) ?? [];
  const clearVisit = () => {
    revision += 1;
    visit.clear();
  };
  const hasStoredBase = (key: string, entry: VisitEntry | undefined): boolean =>
    (entry?.base ?? "absent") !== "absent" || parseDraft(store.read(KEY_PREFIX + key)) !== null;
  const forget = (key: string, carriedDeletion = false) => {
    const dropped = store.write(KEY_PREFIX + key, null);
    if (!dropped && (carriedDeletion || hasStoredBase(key, visit.get(key)))) {
      revision += 1;
      visit.set(key, { base: "stale", draft: null });
      return;
    }
    if (visit.delete(key)) {
      revision += 1;
    }
    if (!dropped) {
      return;
    }
    const keys = indexed();
    if (keys.includes(key)) {
      const rest = keys.filter((k) => k !== key);
      store.write(INDEX_KEY, rest.length === 0 ? null : JSON.stringify(rest));
    }
  };
  const load = (key: string) => {
    const kept = visit.get(key);
    if (kept !== undefined) {
      return kept.draft;
    }
    const draft = parseDraft(store.read(KEY_PREFIX + key));
    if (draft !== null) {
      visit.set(key, { base: "saved", draft });
    }
    return draft;
  };
  const save = (key: string, draft: Draft) => {
    if (isEmptyDraft(draft)) {
      forget(key);
      return;
    }
    revision += 1;
    const previous = visit.get(key);
    const keys = previous?.base === "saved" ? null : indexed();
    const listed =
      keys === null || keys.includes(key) || store.write(INDEX_KEY, JSON.stringify([...keys, key]));
    let base: VisitEntry["base"] = "absent";
    if (listed && store.write(KEY_PREFIX + key, serializeDraft(draft))) {
      base = "saved";
    } else if (hasStoredBase(key, previous)) {
      base = "stale";
    }
    visit.set(key, { base, draft });
  };

  const flushLegacyBases = (): boolean => {
    for (const [key, entry] of visit) {
      const { base, draft } = entry;
      if (base === "saved" || emptyLocalBase(entry)) {
        continue;
      }
      if (draft === null) {
        forget(key, true);
      } else {
        save(key, draft);
      }
      const remaining = visit.get(key);
      if (remaining !== undefined && remaining.base !== "saved") {
        return false;
      }
    }
    return true;
  };

  const restoreDraft = (entry: unknown): void => {
    const parsed = zCarried.safeParse(entry);
    if (!parsed.success) {
      return;
    }
    const { base, cited, images, key } = parsed.data;
    if (base === null) {
      forget(key, true);
      return;
    }
    const fallback = base === undefined ? null : readDraft(base);
    const draft = {
      ...(fallback ?? load(key) ?? EMPTY_DRAFT),
      cited: carriedCitations(cited),
      images: carriedImages(images),
    };
    if (fallback !== null) {
      save(key, draft);
    } else if (draft.cited.length > 0 || draft.images.length > 0) {
      revision += 1;
      visit.set(key, { base: visit.get(key)?.base ?? "absent", draft });
    }
  };
  return {
    clearAll: () => {
      for (const key of indexed()) {
        store.write(KEY_PREFIX + key, null);
      }
      store.write(INDEX_KEY, null);
      clearVisit();
    },
    clearVisit,
    forget,
    load,
    save,
    unkept: () => {
      for (const entry of visit.values()) {
        if (needsCarry(entry)) {
          return true;
        }
      }
      return false;
    },
    carry: async (format = "current") => {
      if (format === "legacy" && !flushLegacyBases()) {
        return null;
      }
      const started = revision;
      try {
        const entries: Promise<CarriedDraft>[] = [];
        for (const [key, entry] of visit) {
          if (needsCarry(entry)) {
            entries.push(carryDraft(key, entry, format === "legacy"));
          }
        }
        const carried = await Promise.all(entries);
        return started === revision ? carried : null;
      } catch {
        // A blob that cannot be read is not safe to reload over.
        return null;
      }
    },
    restoreCarried: (value) => {
      if (Array.isArray(value)) {
        value.forEach(restoreDraft);
      }
    },
  };
}
