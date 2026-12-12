/** overlordd's `{error}` body, a thrown `Error`'s message, or the value as text. */
export function messageOf(thrown: unknown): string {
  if (typeof thrown === "object" && thrown !== null && "error" in thrown) {
    const { error } = thrown;
    if (typeof error === "string") {
      return error;
    }
  }
  if (thrown instanceof Error) {
    return thrown.message;
  }
  return String(thrown);
}

/** The HTTP status each error body overlordd answered with, by the body the sdk throws (which carries none itself). */
const statuses = new WeakMap<object, number>();

/**
 * The error to throw for a failed request, its status remembered; the client's error interceptor calls it for every
 * failed request. A body that is no object (a non-JSON text, an empty body) can't key the map, so it goes out as the
 * object `messageOf` reads the same: `{error: text}`, or the `{}` the sdk would have thrown for an empty one.
 */
export function withStatus(thrown: unknown, status: number): object {
  let body: object;
  if (typeof thrown === "object" && thrown !== null) {
    body = thrown;
  } else if (thrown) {
    body = { error: String(thrown) };
  } else {
    body = {};
  }
  statuses.set(body, status);
  return body;
}

/** Whether overlordd refused the request itself (a 4xx): asking again unchanged gets the same answer. */
export function isClientError(thrown: unknown): boolean {
  const status = typeof thrown === "object" && thrown !== null ? statuses.get(thrown) : undefined;
  return status !== undefined && status >= 400 && status < 500;
}
