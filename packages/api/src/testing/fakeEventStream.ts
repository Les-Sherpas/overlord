import type { ApiPlatform, EventStream, EventStreamHandlers } from "../platform";

/**
 * A fake event stream transport for `testPlatform({ openEventStream })`: the test opens each stream, sends it named
 * events, fails it, and sees the code's own `close`. Every stream opened through `fakeEventStreams().openEventStream` is
 * in `all`, in order.
 */
export class FakeEventStream implements EventStream {
  closed = false;

  constructor(
    readonly url: string,
    readonly names: readonly string[],
    private readonly handlers: EventStreamHandlers,
  ) {}

  /** The connection answered. */
  open(): void {
    this.handlers.onOpen();
  }

  /** One message: its event name, data and, when it has one, its id (`lastEventId`). */
  emit(name: string, data: string, id = ""): void {
    this.handlers.onEvent({ data, lastEventId: id, name });
  }

  /** The connection lost: the transport retries it itself, or, `closed` (a refusal), gives up. */
  fail(closed = false): void {
    this.handlers.onError(closed);
  }

  close(): void {
    this.closed = true;
  }
}

/** A transport that records the streams it opens. */
export function fakeEventStreams(): {
  readonly all: FakeEventStream[];
  readonly last: () => FakeEventStream;
  readonly openEventStream: ApiPlatform["openEventStream"];
} {
  const all: FakeEventStream[] = [];
  return {
    all,
    last: () => {
      const stream = all.at(-1);
      if (stream === undefined) {
        throw new Error("no event stream was opened");
      }
      return stream;
    },
    openEventStream: (url, names, handlers) => {
      const stream = new FakeEventStream(url, names, handlers);
      all.push(stream);
      return stream;
    },
  };
}
