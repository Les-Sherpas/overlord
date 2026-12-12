import { DEFAULT_CATS, type RosterCat, storedRosterSchema } from "@spare-cycles/cats";
import { useSyncExternalStore } from "react";
import { readStored, writeStored } from "@/lib/storage";

const KEY = "overlord-cats";
const ROSTER_KEY = "overlord-cats-roster";
const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of listeners) {
    listener();
  }
}

/** A store that refuses the write (private mode, full) leaves the setting as it was. */
function write(key: string, value: string | null): void {
  if (writeStored(key, value)) {
    notify();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Whether the cats walk the bottom of the page; off unless turned on in this browser. */
export function catsOn(): boolean {
  return readStored(KEY) === "on";
}

export function setCats(on: boolean): void {
  write(KEY, on ? "on" : null);
}

export function useCats(): boolean {
  return useSyncExternalStore(subscribe, catsOn, catsOn);
}

const DEFAULT_ROSTER: readonly RosterCat[] = DEFAULT_CATS.map((cat, i) => ({
  ...cat,
  id: `default-${i}`,
}));

/** The last stored string and what it parsed to: one snapshot per value, as `useSyncExternalStore` needs. */
let cached: { raw: string | null; roster: readonly RosterCat[] } = {
  raw: null,
  roster: DEFAULT_ROSTER,
};

function parseRoster(raw: string): readonly RosterCat[] {
  try {
    const parsed = storedRosterSchema.safeParse(JSON.parse(raw));
    return parsed.success ? parsed.data : DEFAULT_ROSTER;
  } catch {
    return DEFAULT_ROSTER;
  }
}

/** The cats this browser walks, left to right; the four defaults until edited, or when the stored roster is invalid. */
export function catsRoster(): readonly RosterCat[] {
  const raw = readStored(ROSTER_KEY);
  if (raw !== cached.raw) {
    cached = { raw, roster: raw === null ? DEFAULT_ROSTER : parseRoster(raw) };
  }
  return cached.roster;
}

export function setCatsRoster(next: readonly RosterCat[]): void {
  write(ROSTER_KEY, JSON.stringify(next));
}

export function resetCatsRoster(): void {
  write(ROSTER_KEY, null);
}

export function useCatsRoster(): readonly RosterCat[] {
  return useSyncExternalStore(subscribe, catsRoster, catsRoster);
}
