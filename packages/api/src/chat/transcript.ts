import { getApiSessionsByIdTranscript } from "../client/sdk.gen";
import type { Transcript } from "../client/types.gen";
import { FRAME_EVENTS, parseFrame, type SessionEventFrame } from "../events";
import type { EventStream } from "../platform";
import { openEventStream } from "../stream";

/** Which part of the conversation a read asks for: its latest page without either. */
export type TranscriptRange = { readonly after?: string } | { readonly before: string };

/**
 * The session's conversation as recorded so far (`GET /transcript`): its latest page, what came `after` a cursor, or the
 * page above a page's `before`. Null when none is recorded yet (`404`), which is an empty conversation, not a failure.
 * Rejects with the error body when the read fails.
 */
export async function readTranscript(
  session: string,
  project: string,
  range: TranscriptRange = {},
): Promise<Transcript | null> {
  const read = await getApiSessionsByIdTranscript({
    path: { id: session },
    query: { project, ...range },
  });
  if (read.response?.status === 404) {
    return null;
  }
  if (read.error !== undefined || read.data === undefined) {
    throw read.error;
  }
  return read.data;
}

/** The callbacks of a joined session stream. `closed` on an error: the transport gave up and will not reconnect itself. */
type SessionStreamHandlers = {
  readonly onOpen: () => void;
  readonly onError: (closed: boolean) => void;
  readonly onFrame: (frame: SessionEventFrame) => void;
};

/**
 * Joins the session's event stream (`GET /events`) after the cursor `after` (a transcript's `next`), delivering each
 * frame parsed. A dropped connection resumes from the last event id on its own (the transport sends `Last-Event-ID`).
 * One frame that does not fit is dropped and logged: the conversation around it still draws, and a reload rereads it.
 */
export function joinSessionStream(
  session: string,
  project: string,
  after: string,
  handlers: SessionStreamHandlers,
): EventStream {
  const query = new URLSearchParams({ after, project });
  return openEventStream(
    `/api/sessions/${encodeURIComponent(session)}/events?${query}`,
    FRAME_EVENTS,
    {
      onError: handlers.onError,
      onEvent: (event) => {
        const parsed = parseFrame(event.name, event.lastEventId, event.data);
        if (parsed.ok) {
          handlers.onFrame(parsed.frame);
        } else {
          console.error(parsed.error, event.data);
        }
      },
      onOpen: handlers.onOpen,
    },
  );
}
