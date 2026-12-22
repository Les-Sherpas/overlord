import { describe, expect, it } from "vitest";
import { bellOf, centreOf } from "./centre";
import {
  createNotifyStore,
  type Notice,
  type NotifyStore,
  placementOf,
  popOf,
  REPEAT_MS,
  workOf,
} from "./notify";

const base = { area: "Files", cause: "you" } as const;
const failure: Notice = { ...base, kind: "error", title: "Couldn't sign out" };
const copied: Notice = { ...base, key: "path", kind: "success", title: "Path copied" };
const fyi: Notice = {
  ...base,
  cause: "agent",
  kind: "info",
  session: "FlimsyFranklin",
  title: "Opened PR #1204",
};

function fresh(): { store: NotifyStore; tick: (ms: number) => void } {
  let at = 1_000_000;
  const store = createNotifyStore({ now: () => at });
  return {
    store,
    tick: (ms) => {
      at += ms;
    },
  };
}

describe("placementOf", () => {
  it("pops only a failure the owner caused", () => {
    expect(placementOf(failure)).toBe("pop");
    expect(placementOf({ ...failure, cause: "system" })).toBe("centre");
    expect(placementOf({ ...failure, cause: "agent" })).toBe("centre");
    expect(placementOf({ ...base, kind: "warning", title: "w" })).toBe("centre");
    expect(placementOf(fyi)).toBe("centre");
  });

  it("gives a success the owner caused a receipt, and anything undoable its Undo bar", () => {
    expect(placementOf(copied)).toBe("receipt");
    expect(placementOf({ ...copied, undo: { ms: 10_000, run: () => undefined } })).toBe("undo");
    expect(placementOf({ ...base, kind: "loading", title: "Working…" })).toBe("progress");
    expect(placementOf({ ...copied, cause: "agent" })).toBe("centre");
  });
});

describe("notify", () => {
  it("merges the same key within a minute into one row with a count, and starts a new row after", () => {
    const { store, tick } = fresh();
    const repeated: Notice = { ...fyi, key: "pr-1204" };
    const first = store.notify(repeated);
    tick(300);
    const second = store.notify(repeated);
    tick(300);
    store.notify(repeated);
    expect(second).toBe(first);
    expect(store.snapshot().entries).toHaveLength(1);
    expect(store.snapshot().entries[0]).toMatchObject({ again: 2, count: 3 });
    tick(REPEAT_MS);
    store.notify(repeated);
    expect(store.snapshot().entries).toHaveLength(2);
  });

  it("merges a repeat that names no key by what it says and where, not two different messages", () => {
    const { store } = fresh();
    const once = store.notify({ ...base, kind: "error", title: "Couldn't copy" });
    expect(store.notify({ ...base, kind: "error", title: "Couldn't copy" })).toBe(once);
    expect(store.notify({ ...base, kind: "error", title: "Couldn't sign out" })).not.toBe(once);
    expect(store.notify({ ...base, area: "Chat", kind: "error", title: "Couldn't copy" })).not.toBe(
      once,
    );
  });

  it("never merges loading: each operation is its own", () => {
    const { store } = fresh();
    const loading: Notice = { ...base, key: "x", kind: "loading", title: "Pausing…" };
    expect(store.notify(loading)).not.toBe(store.notify(loading));
  });

  it("shows one pop-up for a burst of five and counts the rest, the error first", () => {
    const { store } = fresh();
    store.notify(copied);
    store.notify(fyi);
    store.notify({ ...base, kind: "warning", title: "Answer copied, not sent" });
    store.notify({ ...copied, key: "summarised", title: "Summarised" });
    store.notify(failure);
    const state = store.snapshot();
    expect(popOf(state)?.entry.notice.title).toBe("Couldn't sign out");
    expect(popOf(state)?.more).toBe(0);
    expect(bellOf(state.entries, 0).count).toBe(3);
    expect(workOf(state).receipt?.notice.title).toBe("Summarised");
  });

  it("queues each further pop-up behind the first, in the order they came", () => {
    const { store } = fresh();
    store.notify(failure);
    store.notify({ ...failure, title: "Couldn't copy" });
    store.notify({ ...failure, title: "Couldn't send" });
    const state = store.snapshot();
    expect(popOf(state)?.entry.notice.title).toBe("Couldn't sign out");
    expect(state.pops.map((id) => state.entries.find((e) => e.id === id)?.notice.title)).toEqual([
      "Couldn't sign out",
      "Couldn't copy",
      "Couldn't send",
    ]);
    expect(popOf(state)?.more).toBe(2);
  });

  it("dismissing a pop-up keeps it in the centre, read, and shows the next", () => {
    const { store } = fresh();
    const a = store.notify(failure);
    store.notify({ ...failure, title: "Couldn't copy" });
    store.dismiss(a);
    const state = store.snapshot();
    expect(popOf(state)?.entry.notice.title).toBe("Couldn't copy");
    expect(state.entries.find((e) => e.id === a)).toMatchObject({ live: false, read: true });
  });

  it("skip sends the pop-up to the back of the queue", () => {
    const { store } = fresh();
    store.notify(failure);
    store.notify({ ...failure, title: "Couldn't copy" });
    store.skip();
    expect(popOf(store.snapshot())?.entry.notice.title).toBe("Couldn't copy");
    store.skip();
    expect(popOf(store.snapshot())?.entry.notice.title).toBe("Couldn't sign out");
  });

  it("shows no pop-up while the centre is open, and the queue waits for it", () => {
    const { store } = fresh();
    store.setCentreOpen(true);
    store.notify(failure);
    expect(popOf(store.snapshot())).toBeNull();
    store.setCentreOpen(false);
    expect(popOf(store.snapshot())?.entry.notice.title).toBe("Couldn't sign out");
  });

  it("turns work in flight into its outcome in place, Undo included", () => {
    const { store } = fresh();
    const id = store.notify({ ...base, kind: "loading", title: "Marking done…" });
    expect(workOf(store.snapshot()).progress).toHaveLength(1);
    store.update(id, {
      kind: "success",
      title: "Marked done",
      undo: { ms: 10_000, run: () => undefined },
    });
    const state = store.snapshot();
    expect(state.entries).toHaveLength(1);
    expect(workOf(state).progress).toHaveLength(0);
    expect(workOf(state).undo?.notice.title).toBe("Marked done");
  });

  it("turns work in flight into a pop-up failure, and into nothing on removal", () => {
    const { store } = fresh();
    const id = store.notify({ ...base, kind: "loading", title: "Pausing…" });
    store.update(id, { kind: "error", title: "Couldn't pause merge-guard" });
    expect(popOf(store.snapshot())?.entry.id).toBe(id);
    store.remove(id);
    expect(store.snapshot().entries).toEqual([]);
    expect(popOf(store.snapshot())).toBeNull();
  });

  it("drops a receipt once shown, and keeps one that carries Details (a command) in the centre", () => {
    const { store } = fresh();
    const plain = store.notify(copied);
    const command = store.notify({
      ...base,
      details: "cargo test",
      key: "run",
      kind: "success",
      title: "Running",
    });
    expect(workOf(store.snapshot()).receipt?.id).toBe(command);
    expect(store.snapshot().entries.map((e) => e.id)).toEqual([command]);
    store.dismiss(command);
    expect(store.snapshot().entries[0]).toMatchObject({ live: false, read: true });
    expect(centreOf(store.snapshot().entries, "all", 1_000_000)).toHaveLength(1);
    store.dismiss(plain);
    expect(store.snapshot().entries).toHaveLength(1);
  });

  it("keeps one Undo bar and one receipt at a time", () => {
    const { store } = fresh();
    const undo = { ms: 10_000, run: () => undefined };
    store.notify({ ...copied, key: "a", title: "One", undo });
    store.notify({ ...copied, key: "b", title: "Two", undo });
    expect(workOf(store.snapshot()).undo?.notice.title).toBe("Two");
    store.notify({ ...copied, key: "c", title: "Copied one" });
    store.notify({ ...copied, key: "d", title: "Copied two" });
    expect(workOf(store.snapshot()).receipt?.notice.title).toBe("Copied two");
  });

  it("says a failure's pop-up through its role, and its repeat and a receipt through the live region", () => {
    const { store } = fresh();
    store.notify(failure);
    expect(store.snapshot().announcement).toBeNull();
    store.notify(failure);
    expect(store.snapshot().announcement).toMatchObject({
      assertive: true,
      text: "Failed: Couldn't sign out, 2 times.",
    });
    store.notify(copied);
    expect(store.snapshot().announcement).toMatchObject({ assertive: false, text: "Path copied" });
    store.notify(copied);
    expect(store.snapshot().announcement?.text).toBe("Path copied, 2 times");
    store.notify(fyi);
    expect(store.snapshot().announcement?.text).toBe("New in notifications: Opened PR #1204");
  });

  it("does not announce a progress step, only its start and its outcome", () => {
    const { store } = fresh();
    const id = store.notify({ ...base, kind: "loading", title: "Uploading", body: "1 of 3" });
    const started = store.snapshot().announcement;
    store.update(id, { body: "2 of 3" });
    expect(store.snapshot().announcement).toBe(started);
    store.update(id, { kind: "success", title: "Uploaded" });
    expect(store.snapshot().announcement?.text).toBe("Uploaded");
  });

  it("tilts the bell for what arrives quietly, never for a pop-up or a receipt", () => {
    const { store } = fresh();
    store.notify(failure);
    store.notify(copied);
    expect(store.snapshot().arrivals).toBe(0);
    store.notify(fyi);
    expect(store.snapshot().arrivals).toBe(1);
  });

  it("keeps the newest hundred", () => {
    const { store } = fresh();
    for (let i = 0; i < 130; i++) {
      store.notify({ ...fyi, title: `n${i}` });
    }
    const { entries } = store.snapshot();
    expect(entries).toHaveLength(100);
    expect(entries[0]?.notice.title).toBe("n129");
  });

  it("tells its listeners and stops after unsubscribe", () => {
    const { store } = fresh();
    let heard = 0;
    const off = store.subscribe(() => {
      heard += 1;
    });
    store.notify(fyi);
    off();
    store.notify(fyi);
    expect(heard).toBe(1);
  });
});

describe("history across a reload", () => {
  it("restores the centre without its buttons and nothing on screen", () => {
    const kept = new Map<string, string>();
    const storage = {
      read: (key: string) => kept.get(key) ?? null,
      write: (key: string, value: string | null) => {
        if (value === null) kept.delete(key);
        else kept.set(key, value);
        return true;
      },
    };
    const was = createNotifyStore({ now: () => 5, store: storage, storageKey: "n" });
    was.notify({ ...failure, action: { label: "Retry", run: () => undefined } });
    was.notify(copied);
    const again = createNotifyStore({ now: () => 9, store: storage, storageKey: "n" });
    const { entries, pops } = again.snapshot();
    expect(entries.map((e) => e.notice.title)).toEqual(["Couldn't sign out"]);
    expect(entries[0]).toMatchObject({ live: false });
    expect(entries[0]?.notice.action).toBeUndefined();
    expect(pops).toEqual([]);
    expect(again.notify(fyi)).toBeGreaterThan(entries[0]?.id ?? 0);
  });

  it("does not save in-flight work, but saves the failure it settles into", () => {
    let saved: string | null = null;
    const storage = {
      read: () => saved,
      write: (_key: string, value: string | null) => {
        saved = value;
        return true;
      },
    };
    const options = { now: () => 5, store: storage, storageKey: "n" };
    const original = createNotifyStore(options);
    original.notify(fyi);
    const id = original.notify({ ...base, kind: "loading", title: "Uploading…" });
    expect(saved).not.toContain("Uploading…");
    expect(
      createNotifyStore(options)
        .snapshot()
        .entries.map((e) => e.notice.title),
    ).toEqual([fyi.title]);
    original.update(id, { kind: "error", title: "Upload failed" });
    expect(
      createNotifyStore(options)
        .snapshot()
        .entries.map((e) => e.notice.title),
    ).toEqual(["Upload failed", fyi.title]);
  });

  it("drops in-flight rows saved by an older version", () => {
    const stored = JSON.stringify([
      {
        id: 2,
        live: false,
        notice: { ...base, kind: "loading", title: "Uploading…" },
        placement: "progress",
      },
      { id: 1, live: false, notice: fyi, placement: "centre" },
    ]);
    const restored = createNotifyStore({
      now: () => 0,
      store: { read: () => stored, write: () => true },
      storageKey: "n",
    });
    expect(restored.snapshot().entries.map((e) => e.notice.title)).toEqual([fyi.title]);
  });

  it("drops a stored entry of a kind no longer known: an ask's old pop-up", () => {
    const stored = JSON.stringify([
      { id: 1, live: false, notice: { ...fyi, kind: "decision" }, placement: "pop" },
      { id: 2, live: false, notice: fyi, placement: "centre" },
    ]);
    const store = createNotifyStore({
      now: () => 0,
      store: { read: () => stored, write: () => true },
      storageKey: "n",
    });
    expect(store.snapshot().entries.map((e) => e.id)).toEqual([2]);
  });

  it("starts empty from an unreadable store", () => {
    const store = createNotifyStore({
      now: () => 0,
      store: { read: () => "{not json", write: () => true },
      storageKey: "n",
    });
    expect(store.snapshot().entries).toEqual([]);
  });
});

describe("centreOf and bellOf", () => {
  it("groups by session and ticket, newest group first, under time headings, receipts left out", () => {
    const { store, tick } = fresh();
    store.notify({ ...fyi, session: "Old", title: "Long ago" });
    tick(20 * 60_000);
    store.notify({ ...fyi, session: "FlimsyFranklin", ticket: "composer", title: "Opened PR" });
    store.notify({ ...fyi, session: "FlimsyFranklin", ticket: "composer", title: "Merged PR" });
    store.notify({ ...fyi, session: "FlimsyFranklin", ticket: "other", title: "Elsewhere" });
    store.notify(copied);
    const now = 1_000_000 + 20 * 60_000;
    const sections = centreOf(store.snapshot().entries, "all", now);
    expect(sections.map((s) => s.label)).toEqual(["Last 10 minutes", "Earlier"]);
    const recent = sections[0]?.groups ?? [];
    expect(recent.map((g) => [g.session, g.ticket, g.entries.length])).toEqual([
      ["FlimsyFranklin", "other", 1],
      ["FlimsyFranklin", "composer", 2],
    ]);
    expect(recent[1]?.entries.map((e) => e.notice.title)).toEqual(["Merged PR", "Opened PR"]);
  });

  it("filters Unread and Needs you", () => {
    const { store } = fresh();
    const read = store.notify(fyi);
    store.markRead(read);
    store.notify({ ...fyi, title: "Unread one" });
    const failed = store.notify({ ...failure, cause: "system", title: "Background failure" });
    const titles = (filter: "all" | "unread" | "needs") =>
      centreOf(store.snapshot().entries, filter, 1_000_000)
        .flatMap((s) => s.groups.flatMap((g) => g.entries))
        .map((e) => e.notice.title)
        .toSorted();
    expect(titles("unread")).toEqual(["Background failure", "Unread one"]);
    expect(titles("needs")).toEqual(["Background failure"]);
    store.markRead(failed);
    expect(titles("needs")).toEqual([]);
  });

  it("counts what is unread and the open asks, and says when an ask needs the owner", () => {
    const { store } = fresh();
    store.notify(fyi);
    store.notify({ ...base, kind: "loading", title: "Working" });
    store.notify(copied);
    expect(bellOf(store.snapshot().entries, 0)).toEqual({ count: 1, needsYou: false });
    expect(bellOf(store.snapshot().entries, 2)).toEqual({ count: 3, needsYou: true });
    store.markAllRead();
    expect(bellOf(store.snapshot().entries, 0)).toEqual({ count: 0, needsYou: false });
  });
});
