import { postApiPinsByIdDone, postApiPinsByIdUndone } from "../client/sdk.gen";

/** `POST /api/pins/:id/done`: the pin ended, as `overlord pin done` would. */
export function writePinDone(project: string, id: string) {
  return postApiPinsByIdDone({ path: { id }, query: { project }, throwOnError: true });
}

/** `POST /api/pins/:id/undone`: the pin open again, its condition and expiry as they were. */
export function writePinUndone(project: string, id: string) {
  return postApiPinsByIdUndone({ path: { id }, query: { project }, throwOnError: true });
}
