import { postApiAlertsByIdDismiss } from "../client/sdk.gen";

/** Dismisses every episode in `keys` until it recurs. */
export function dismissAlerts(project: string, keys: readonly string[]) {
  return Promise.all(
    keys.map((id) =>
      postApiAlertsByIdDismiss({ path: { id }, query: { project }, throwOnError: true }),
    ),
  );
}
