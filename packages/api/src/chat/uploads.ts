import { useCallback } from "react";
import { postApiSessionsByIdUploads } from "../client/sdk.gen";
import type { Uploaded } from "../client/types.gen";

/**
 * `POST /sessions/{id}/uploads` for `session`: the file's raw bytes stored on the host, resolving where; rejects with
 * overlordd's refusal (413 over 100 MiB, in words that say what to do). Stable per session.
 */
export function useUploadFile(
  session: string,
  project: string,
): (file: Blob, name: string) => Promise<Uploaded> {
  return useCallback(
    async (file: Blob, name: string) =>
      (
        await postApiSessionsByIdUploads({
          body: file,
          path: { id: session },
          query: { name, project },
          // The generated zod reads a binary body as a string and would refuse the Blob; overlordd checks the query.
          requestValidator: async () => undefined,
          throwOnError: true,
        })
      ).data,
    [session, project],
  );
}
