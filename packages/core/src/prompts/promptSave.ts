import type { BlastRadiusV1, ProblemV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import {
  type PromptChange,
  type PromptWritten,
  usePromptWrites,
} from "@overlord/api/prompts/roles";
import { useState } from "react";
import { needsConfirm, refuses } from "./roles";

/** A change previewed and waiting for its confirm: what it reaches, and why its last write failed, if it did. */
export type Pending = {
  readonly change: PromptChange;
  readonly blast: BlastRadiusV1;
  readonly failure: string | null;
};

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
  const [pending, setPending] = useState<Pending | null>(null);
  const [refused, setRefused] = useState<readonly ProblemV1[]>([]);
  const [error, setError] = useState<string | null>(null);

  const written = async (change: PromptChange, blast: BlastRadiusV1, note: string) => {
    let answer: PromptWritten;
    try {
      answer = await write.mutateAsync({ change, confirm: blast.confirm, note });
    } catch (thrown) {
      const failure = messageOf(thrown);
      try {
        setPending({ blast: await preview.mutateAsync(change), change, failure });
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
