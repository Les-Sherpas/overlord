import { postApiSessionsByIdComposerPrediction } from "../client/sdk.gen";
import type { ComposerPrediction, ComposerPredictionBody } from "../client/types.gen";

/**
 * `POST /composer-prediction`: tells the session's omp what the composer did with its next-message offer. `subscribe`
 * is the first call that makes omp request offers at all, and answers the current one; `shown` and `accepted` feed
 * omp's own journal and stats. Rejects when overlordd refuses; a stock omp answers `supported: false` and is sent nothing.
 */
export async function tellComposerPrediction(
  session: string,
  project: string,
  body: ComposerPredictionBody,
): Promise<ComposerPrediction> {
  const { data } = await postApiSessionsByIdComposerPrediction({
    body,
    path: { id: session },
    query: { project },
    throwOnError: true,
  });
  return data;
}
