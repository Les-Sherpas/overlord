/**
 * A fake `EventSource` (jsdom has none): the test opens it, sends it named events, fails it, and sees the code's own
 * `close`. Every one built since the last reset is in `FakeEventSource.all`; `src/test/setup.ts` stubs the global with
 * it before each test.
 */
export class FakeEventSource {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSED = 2;
  static all: FakeEventSource[] = [];

  /** The newest one built. */
  static last(): FakeEventSource {
    const source = FakeEventSource.all.at(-1);
    if (source === undefined) {
      throw new Error("no EventSource was opened");
    }
    return source;
  }

  readonly url: string;
  readonly withCredentials: boolean;
  readonly listeners = new Map<string, ((event: MessageEvent) => void)[]>();
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  readyState = FakeEventSource.CONNECTING;
  closed = false;

  constructor(url: string, init?: EventSourceInit) {
    this.url = url;
    this.withCredentials = init?.withCredentials ?? false;
    FakeEventSource.all.push(this);
  }

  addEventListener(name: string, fn: (event: MessageEvent) => void): void {
    this.listeners.set(name, [...(this.listeners.get(name) ?? []), fn]);
  }

  /** The connection answered. */
  open(): void {
    this.readyState = FakeEventSource.OPEN;
    this.onopen?.();
  }

  /** One message: its event name, data and, when it has one, its id (`lastEventId`). */
  emit(name: string, data: string, id = ""): void {
    for (const fn of this.listeners.get(name) ?? []) {
      fn({ data, lastEventId: id } as MessageEvent);
    }
  }

  /** The connection lost: the browser retries it itself (`CONNECTING`), or, `refused` (a non-200), gives up (`CLOSED`). */
  fail(refused = false): void {
    this.readyState = refused ? FakeEventSource.CLOSED : FakeEventSource.CONNECTING;
    this.onerror?.();
  }

  close(): void {
    this.closed = true;
    this.readyState = FakeEventSource.CLOSED;
  }
}
