import type { IncludeV1, ProblemV1, Profile } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { useStackWrites } from "@overlord/api/prompts/roles";
import { useState } from "react";
import { refuses, stackWithout } from "./roles";

/**
 * Taking one entry out of `role`'s stack, as a missing part's row offers: preview the stack without it, then write it
 * under the confirm the preview answered. The change reaches this role alone and a missing part holds no rule, so no
 * dialog asks first; a preview whose problems refuse it stops there (`refused`), a failed write says why (`error`).
 */
export function useStackRemove({
  project,
  role,
  stack,
}: {
  readonly project: string;
  readonly role: Profile;
  readonly stack: readonly IncludeV1[];
}) {
  const { preview, write } = useStackWrites(project, role);
  const [refused, setRefused] = useState<readonly ProblemV1[]>([]);
  const [error, setError] = useState<string | null>(null);

  const remove = async (part: string) => {
    setError(null);
    setRefused([]);
    const includes = stackWithout(stack, part);
    try {
      const blast = await preview.mutateAsync(includes);
      const refusing = blast.problems.filter(refuses);
      if (refusing.length > 0) {
        setRefused(refusing);
        return;
      }
      await write.mutateAsync({ confirm: blast.confirm, includes });
    } catch (thrown) {
      setError(messageOf(thrown));
    }
  };

  return { busy: preview.isPending || write.isPending, error, refused, remove };
}
