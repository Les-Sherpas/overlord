import { queryOptions } from "@tanstack/react-query";
import { getApiChantiersQueryKey } from "../client/@tanstack/react-query.gen";
import {
  getApiChantiers,
  postApiChantiersAdd,
  postApiChantiersDone,
  postApiChantiersUndone,
} from "../client/sdk.gen";
import type { ChantierStep } from "../client/types.gen";
import { sdkQuery } from "../query";

const readChantiers = sdkQuery(getApiChantiers, getApiChantiersQueryKey);

/**
 * The steps still to do of the owner's chantiers file (`chantiers.file`), `configured: false` while the file and the done
 * file are not both set. The change stream's `chantiers` topic reads it again whenever the file changes, whoever wrote it.
 */
export function chantiersQuery(project: string) {
  return queryOptions(readChantiers({ query: { project } }));
}

/** `POST /api/chantiers/done`: the step's line moves from the chantiers file to the done file. */
export function writeChantierDone(project: string, chantier: string, step: ChantierStep) {
  return postApiChantiersDone({
    body: { chantier, text: step.text },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/chantiers/undone`: the step's line back in the chantiers file, out of the done file. */
export function writeChantierUndone(project: string, chantier: string, step: ChantierStep) {
  return postApiChantiersUndone({
    body: { chantier, line: step.line, position: step.position, text: step.text },
    query: { project },
    throwOnError: true,
  });
}

/** `POST /api/chantiers/add`: `- [ ] text` under `chantier` (its heading added when missing). */
export function writeChantierAdd(project: string, chantier: string, text: string) {
  return postApiChantiersAdd({ body: { chantier, text }, query: { project }, throwOnError: true });
}
