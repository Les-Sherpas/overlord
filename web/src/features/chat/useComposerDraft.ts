import type { PendingCitation } from "@overlord/core/chat/cite";
import { type Draft, draftKey } from "@overlord/core/chat/draft";
import {
  type Dispatch,
  type RefObject,
  type SetStateAction,
  useEffect,
  useRef,
  useState,
} from "react";
import { composerDrafts } from "./drafts";

/** The chat's draft as one composer holds it: what it started from, and what it saved last. */
export type ComposerDraft = {
  /** The draft this chat was left with, read once at mount: the box, attachments and excerpts start from it. */
  readonly kept: Draft | null;
  /**
   * A sent prompt emptied the box: once the composer is gone, the draft it left is forgotten, and only that one (the
   * user may have come back and written another since).
   */
  readonly forgetSent: () => void;
  readonly at: string;
  readonly lastSaved: RefObject<Draft | null>;
};

/**
 * The draft of the chat with `session` of `project` for one composer: read once at mount, the excerpts it cited put back
 * ahead of any cited since through `setCited` (the page owns them). `useSavedDraft` keeps every change after.
 */
export function useComposerDraft(
  project: string,
  session: string,
  setCited: Dispatch<SetStateAction<readonly PendingCitation[]>>,
): ComposerDraft {
  const at = draftKey(project, session);
  const [kept] = useState(() => composerDrafts.load(at));
  const mounted = useRef(true);
  const lastSaved = useRef<Draft | null>(null);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once, on mount: the draft read then.
  useEffect(() => {
    if (kept !== null && kept.cited.length > 0) {
      setCited((now) => [
        ...kept.cited,
        ...now.filter((c) => !kept.cited.some((k) => k.id === c.id)),
      ]);
    }
  }, []);
  const forgetSent = () => {
    if (!mounted.current && composerDrafts.load(at) === lastSaved.current) {
      composerDrafts.forget(at);
    }
  };
  return { at, forgetSent, kept, lastSaved };
}

/** Every change is the chat's draft at once: leaving the page keeps it, and a send, which empties it, forgets it. */
export function useSavedDraft(
  { at, lastSaved }: ComposerDraft,
  {
    caret,
    cited,
    files,
    images,
    imageBlobs,
    refs,
    text,
  }: Omit<Draft, "images"> & {
    readonly images: readonly unknown[];
    readonly imageBlobs: () => readonly Blob[];
  },
): void {
  useEffect(() => {
    const draft: Draft = {
      caret,
      cited,
      files: files.filter((f) => f.path !== null),
      images: images.length === 0 ? [] : imageBlobs(),
      refs,
      text,
    };
    composerDrafts.save(at, draft);
    lastSaved.current = composerDrafts.load(at);
  }, [at, lastSaved, caret, cited, files, images, imageBlobs, refs, text]);
}
