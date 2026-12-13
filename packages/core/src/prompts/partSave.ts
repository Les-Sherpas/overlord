import type { BlastRadiusV1, ProblemV1 } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { type PartEdit, usePartWrites } from "@overlord/api/prompts/roles";
import { useState } from "react";
import { needsConfirm, refuses } from "./roles";

/** An edit previewed and waiting for its confirm: what it reaches, and why its last write failed, if it did. */
export type Pending = {
  readonly edit: PartEdit;
  readonly blast: BlastRadiusV1;
  readonly failure: string | null;
};

/**
 * The one way an edit of a part is saved, from its own page or in place in a role's stack: preview it, then write it
 * under the confirm the preview answered. A preview whose problems refuse the edit stops there (`refused`, said at the
 * editor). A shared part's edit, or one with a warning to read, waits in `pending` for `confirm` (the dialog naming who
 * it reaches); any other is written at once. A write that fails (the part moved since the preview, a refusal) is
 * previewed again and stays pending with the failure said, so the dialog always shows what saving does now.
 * `onSaved` runs once a write lands.
 */
export function usePartSave({
  project,
  part,
  shared,
  onSaved,
}: {
  readonly project: string;
  readonly part: string;
  readonly shared: boolean;
  readonly onSaved: () => void;
}) {
  const { preview, write } = usePartWrites(project, part);
  const [pending, setPending] = useState<Pending | null>(null);
  const [refused, setRefused] = useState<readonly ProblemV1[]>([]);
  const [error, setError] = useState<string | null>(null);

  const written = async (edit: PartEdit, blast: BlastRadiusV1, note: string) => {
    try {
      await write.mutateAsync({ confirm: blast.confirm, edit, note });
    } catch (thrown) {
      const failure = messageOf(thrown);
      try {
        setPending({ blast: await preview.mutateAsync(edit), edit, failure });
      } catch (again) {
        setPending(null);
        setError(`${failure} ${messageOf(again)}`);
      }
      return;
    }
    setPending(null);
    onSaved();
  };

  const save = async (edit: PartEdit) => {
    setError(null);
    setRefused([]);
    let blast: BlastRadiusV1;
    try {
      blast = await preview.mutateAsync(edit);
    } catch (thrown) {
      setError(messageOf(thrown));
      return;
    }
    const refusing = blast.problems.filter(refuses);
    if (refusing.length > 0) {
      setRefused(refusing);
      return;
    }
    if (needsConfirm(blast, shared)) {
      setPending({ blast, edit, failure: null });
      return;
    }
    await written(edit, blast, "");
  };

  return {
    busy: preview.isPending || write.isPending,
    cancel: () => setPending(null),
    confirm: async (note: string) => {
      if (pending !== null) {
        await written(pending.edit, pending.blast, note);
      }
    },
    error,
    pending,
    refused,
    save,
  };
}
