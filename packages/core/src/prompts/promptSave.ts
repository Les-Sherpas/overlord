import type { BlastRadiusV1, PartV1, ProblemV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  freshPart,
  invalidatePrompts,
  type PartEdit,
  type PromptChange,
  type PromptWritten,
  usePromptWrites,
} from "@overlord/api/prompts/roles";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { needsConfirm, refuses } from "./roles";

/**
 * A change previewed and waiting for its confirm: what it reaches, why its last write failed, if it did, and the part's
 * revision it was built over (null: built over whatever the preview reads).
 */
export type Pending = {
  readonly change: PromptChange;
  readonly blast: BlastRadiusV1;
  readonly failure: string | null;
  readonly base: number | null;
};

/**
 * Why `change` cannot be written over `blast`: what it was built over is not what the preview read (it changed since,
 * in another tab or by another write), so writing it would put back what changed. A stack change is built over its
 * `revision`; a part's change over `base`, the part's revision its draft was checked against (null: none). Null when
 * nothing moved.
 */
export function staleChange(
  change: PromptChange,
  blast: BlastRadiusV1,
  base: number | null,
): string | null {
  const now = blast.confirm.revision;
  if (change.on === "stack") {
    return change.revision === now
      ? null
      : `This role's stack changed since it was read (revision ${change.revision}, now ${now}). It is read again: make the change once more.`;
  }
  return base === null || base === now
    ? null
    : `This part changed since it was read (revision ${base}, now ${now}). It is read again: save once more.`;
}

/** Keeps an async preflight owned by the attempt that started it, not by a later open of the same view. */
export function usePromptAttempt() {
  const generation = useRef(0);
  const cancel = useCallback(() => {
    generation.current += 1;
  }, []);
  useLayoutEffect(() => cancel, [cancel]);

  const begin = () => {
    const started = ++generation.current;
    return () => started === generation.current;
  };

  return { begin, cancel };
}

type Saved = (written: PromptWritten, change: PromptChange) => void;

type Attempt = {
  readonly active: () => boolean;
  readonly onSaved: Saved | undefined;
};

type PendingSave = Pending & { readonly attempt: Attempt };

/**
 * The one way Settings → Roles saves a change, from a shared part's page or in place in a role's stack: preview it,
 * then write it under the confirm the preview answered. A preview whose problems refuse the change stops there
 * (`refused`, said where the change was made). A change that reaches more than its own role (`confirmed`: a shared
 * part's edit, a fork, a promotion, a deletion, a stack set), or one with a warning to read, waits in `pending` for
 * `confirm` (the dialog naming who it reaches); any other is written at once. A write that fails (something moved
 * since the preview, a refusal) is previewed again and stays pending with the failure said, so the dialog always shows
 * what saving does now. A change built over what moved since is refused (`staleChange`) and the prompts read again.
 * `saveDraft` saves a draft over the part as overlordd reads it now. `onSaved` runs with the write's answer once it
 * lands.
 */
export function usePromptSave({
  project,
  confirmed,
  onSaved,
}: {
  readonly project: string;
  readonly confirmed: boolean;
  readonly onSaved?: Saved | undefined;
}) {
  const { preview, write } = usePromptWrites(project);
  const queryClient = useQueryClient();
  const attempt = usePromptAttempt();
  const [pending, setPending] = useState<PendingSave | null>(null);
  const [refused, setRefused] = useState<readonly ProblemV1[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [reading, setReading] = useState(false);

  const clearFeedback = () => {
    setPending(null);
    setError(null);
    setRefused([]);
  };
  const begin = (): Attempt => {
    clearFeedback();
    return { active: attempt.begin(), onSaved };
  };

  /** Refuses a change built over what moved since, and reads the prompts again; true when it did. */
  const refusedStale = (
    change: PromptChange,
    blast: BlastRadiusV1,
    base: number | null,
  ): boolean => {
    const stale = staleChange(change, blast, base);
    if (stale === null) {
      return false;
    }
    setPending(null);
    setError(stale);
    void invalidatePrompts(queryClient);
    return true;
  };

  const retryPreview = async ({ attempt, change, base }: PendingSave, failure: string) => {
    if (!attempt.active()) {
      return;
    }
    try {
      const blast = await preview.mutateAsync(change);
      if (attempt.active() && !refusedStale(change, blast, base)) {
        setPending({ attempt, base, blast, change, failure });
      }
    } catch (again) {
      if (attempt.active()) {
        setPending(null);
        setError(`${failure} ${messageOf(again)}`);
      }
    }
  };

  const written = async (reviewed: PendingSave, note: string) => {
    const { attempt, change, blast } = reviewed;
    let answer: PromptWritten;
    try {
      answer = await write.mutateAsync({ change, confirm: blast.confirm, note });
    } catch (thrown) {
      await retryPreview(reviewed, messageOf(thrown));
      return;
    }
    if (attempt.active()) {
      setPending(null);
    }
    // A dispatched write has landed even if its editor closed. Its callback owns the submitted snapshot.
    attempt.onSaved?.(answer, change);
  };

  const previewAndSave = async (attempt: Attempt, change: PromptChange, base: number | null) => {
    let blast: BlastRadiusV1;
    try {
      blast = await preview.mutateAsync(change);
    } catch (thrown) {
      if (attempt.active()) {
        setError(messageOf(thrown));
      }
      return;
    }
    if (!attempt.active() || refusedStale(change, blast, base)) {
      return;
    }
    const refusing = blast.problems.filter(refuses);
    if (refusing.length > 0) {
      setRefused(refusing);
      return;
    }
    const reviewed = { attempt, base, blast, change, failure: null };
    if (needsConfirm(blast, confirmed)) {
      setPending(reviewed);
      return;
    }
    await written(reviewed, "");
  };

  /** Previews `change`, then writes it or asks its confirm. */
  const save = (change: PromptChange) => previewAndSave(begin(), change, null);

  /**
   * Saves a draft of part `part`: reads the part as overlordd has it now (the editor's cache takes it, so a text saved
   * since shows at once), lets `edit` build the change over it, then saves that change over the revision read. `edit`
   * answers null to save nothing: the draft was typed over a text that changed since, or changes nothing.
   */
  const saveDraft = async (part: string, edit: (now: PartV1) => PartEdit | null) => {
    const attempt = begin();
    setReading(true);
    let now: PartV1;
    try {
      now = await freshPart(queryClient, project, part);
    } catch (thrown) {
      if (attempt.active()) {
        setError(messageOf(thrown));
      }
      return;
    } finally {
      if (attempt.active()) {
        setReading(false);
      }
    }
    if (!attempt.active()) {
      return;
    }
    const change = edit(now);
    if (change !== null) {
      await previewAndSave(attempt, { change, on: "part", part }, now.part.revision);
    }
  };

  return {
    busy: reading || preview.isPending || write.isPending,
    cancel: () => {
      attempt.cancel();
      clearFeedback();
      setReading(false);
      preview.reset();
    },
    confirm: async (note: string) => {
      if (pending?.attempt.active() && !write.isPending) {
        await written(pending, note);
      }
    },
    error,
    pending,
    refused,
    save,
    saveDraft,
  };
}
