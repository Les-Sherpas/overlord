import {
  deleteApiSpinoffsBySpinoff,
  postApiSessionsByIdSpinoff,
  postApiSpinoffsBySpinoffAbort,
  postApiSpinoffsBySpinoffPing,
  postApiSpinoffsBySpinoffPrompt,
} from "../client/sdk.gen";
import { FRAME_EVENTS, parseFrame, type SessionEventFrame } from "../events";
import type { EventStream } from "../platform";
import { openEventStream } from "../stream";

/** Forks `session` into a spin-off (a disposable copy of it that answers on its own); resolves with the spin-off's id. */
export async function openSpinoff(project: string, session: string): Promise<string> {
  const opened = await postApiSessionsByIdSpinoff({
    body: {},
    path: { id: session },
    query: { project },
    throwOnError: true,
  });
  return opened.data.id;
}

/** `message` to the spin-off: the fork answers it; nothing reaches the session it was forked from. */
export function promptSpinoff(spinoff: string, message: string) {
  return postApiSpinoffsBySpinoffPrompt({
    body: { message },
    path: { spinoff },
    throwOnError: true,
  });
}

/** The spin-off stops what it is doing right now. */
export function abortSpinoff(spinoff: string) {
  return postApiSpinoffsBySpinoffAbort({ body: {}, path: { spinoff }, throwOnError: true });
}

/** Tells overlordd the browser still shows the spin-off: one that hears nothing for a minute and a half is destroyed. */
export function pingSpinoff(spinoff: string) {
  return postApiSpinoffsBySpinoffPing({ body: {}, path: { spinoff }, throwOnError: true });
}

/** Destroys the spin-off for good: its process and its transcript. Safe to repeat. */
export function closeSpinoff(spinoff: string) {
  return deleteApiSpinoffsBySpinoff({ path: { spinoff }, throwOnError: true });
}

/** The callbacks of a joined spin-off stream. `closed` on an error: the transport gave up and will not reconnect itself. */
type SpinoffStreamHandlers = {
  readonly onOpen: () => void;
  readonly onError: (closed: boolean) => void;
  readonly onFrame: (frame: SessionEventFrame) => void;
};

/** The spin-off's live events, from now on, each frame parsed; a frame that does not fit is dropped and logged. */
export function joinSpinoffStream(
  spinoff: string,
  handlers: SpinoffStreamHandlers,
): EventStream {
  return openEventStream(`/api/spinoffs/${encodeURIComponent(spinoff)}/events`, FRAME_EVENTS, {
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
  });
}
