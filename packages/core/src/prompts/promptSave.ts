import type { BlastRadiusV1, ProblemV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  invalidatePrompts,
  type PromptChange,
  type PromptWritten,
  usePromptWrites,
} from "@overlord/api/prompts/roles";
import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { needsConfirm, refuses } from "./roles";

/** A change previewed and waiting for its confirm: what it reaches, and why its last write failed, if it did. */
export type Pending = {
  readonly change: PromptChange;
  readonly blast: BlastRadiusV1;
  readonly failure: string | null;
};

/**
 * Why a stack change cannot be written over `blast`: the stack it was built over is not the one the preview read (it
 * changed since the roles were read, in another tab or by another write), so writing it would put back what changed.
 * Null for a part's change, and for a stack built over the preview's revision.
 */
export function staleStack(change: PromptChange, blast: BlastRadiusV1): string | null {
  if (change.on !== "stack" || change.revision === blast.confirm.revision) {
    return null;
  }
  return `This role's stack changed since it was read (revision ${change.revision}, now ${blast.confirm.revision}). It is read again: make the change once more.`;
}

/**
 * The one way Settings → Roles saves a change, from a shared part's page or in place in a role's stack: preview it,
 * then write it under the confirm the preview answered. A preview whose problems refuse the change stops there
 * (`refused`, said where the change was made). A change that reaches more than its own role (`confirmed`: a shared
 * part's edit, a fork, a promotion, a deletion, a stack set), or one with a warning to read, waits in `pending` for
 * `confirm` (the dialog naming who it reaches); any other is written at once. A write that fails (something moved
 * since the preview, a refusal) is previewed again and stays pending with the failure said, so the dialog always shows
 * what saving does now. `onSaved` runs with the write's answer once it lands.
 */
export function usePromptSave({
  project,
  confirmed,
  onSaved,
}: {
  readonly project: string;
  readonly confirmed: boolean;
  readonly onSaved: (written: PromptWritten) => void;
}) {
  const { preview, write } = usePromptWrites(project);
  const queryClient = useQueryClient();
  const [pending, setPending] = useState<Pending | null>(null);
  const [refused, setRefused] = useState<readonly ProblemV1[]>([]);
  const [error, setError] = useState<string | null>(null);

  /** Refuses a stack change built over a stack that moved, and reads the roles again; true when it did. */
  const refusedStale = (change: PromptChange, blast: BlastRadiusV1): boolean => {
    const stale = staleStack(change, blast);
    if (stale === null) {
      return false;
    }
    setPending(null);
    setError(stale);
    void invalidatePrompts(queryClient);
    return true;
  };

  const written = async (change: PromptChange, blast: BlastRadiusV1, note: string) => {
    let answer: PromptWritten;
    try {
      answer = await write.mutateAsync({ change, confirm: blast.confirm, note });
    } catch (thrown) {
      const failure = messageOf(thrown);
      try {
        const now = await preview.mutateAsync(change);
        if (refusedStale(change, now)) {
          return;
        }
        setPending({ blast: now, change, failure });
      } catch (again) {
        setPending(null);
        setError(`${failure} ${messageOf(again)}`);
      }
      return;
    }
    setPending(null);
    onSaved(answer);
  };

  const save = async (change: PromptChange) => {
    setError(null);
    setRefused([]);
    let blast: BlastRadiusV1;
    try {
      blast = await preview.mutateAsync(change);
    } catch (thrown) {
      setError(messageOf(thrown));
      return;
    }
    if (refusedStale(change, blast)) {
      return;
    }
    const refusing = blast.problems.filter(refuses);
    if (refusing.length > 0) {
      setRefused(refusing);
      return;
    }
    if (needsConfirm(blast, confirmed)) {
      setPending({ blast, change, failure: null });
      return;
    }
    await written(change, blast, "");
  };

  return {
    busy: preview.isPending || write.isPending,
    cancel: () => setPending(null),
    confirm: async (note: string) => {
      if (pending !== null) {
        await written(pending.change, pending.blast, note);
      }
    },
    error,
    pending,
    refused,
    save,
  };
}
