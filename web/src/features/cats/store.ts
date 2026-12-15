import { DEFAULT_CATS, type RosterCat, storedRosterSchema } from "@spare-cycles/cats";
import { useSyncExternalStore } from "react";
import { storedSetting } from "@/lib/storedSetting";

const KEY = "overlord-cats";
const ROSTER_KEY = "overlord-cats-roster";

// Neither follows another tab: a change there shows here on the next load.
const cats = storedSetting([KEY], ([raw]) => raw === "on");

/** Whether the cats walk the bottom of the page; off unless turned on in this browser. */
export function catsOn(): boolean {
  return cats.now();
}

export function setCats(on: boolean): void {
  cats.write(KEY, on ? "on" : null);
}

export function useCats(): boolean {
  return useSyncExternalStore(cats.subscribe, catsOn, catsOn);
}

const DEFAULT_ROSTER: readonly RosterCat[] = DEFAULT_CATS.map((cat, i) => ({
  ...cat,
  id: `default-${i}`,
}));

function parseRoster(raw: string | null | undefined): readonly RosterCat[] {
  if (raw == null) {
    return DEFAULT_ROSTER;
  }
  try {
    const parsed = storedRosterSchema.safeParse(JSON.parse(raw));
    return parsed.success ? parsed.data : DEFAULT_ROSTER;
  } catch {
    return DEFAULT_ROSTER;
  }
}

const roster = storedSetting([ROSTER_KEY], ([raw]) => parseRoster(raw));

/** The cats this browser walks, left to right; the four defaults until edited, or when the stored roster is invalid. */
export function catsRoster(): readonly RosterCat[] {
  return roster.now();
}

export function setCatsRoster(next: readonly RosterCat[]): void {
  roster.write(ROSTER_KEY, JSON.stringify(next));
}

export function resetCatsRoster(): void {
  roster.write(ROSTER_KEY, null);
}

export function useCatsRoster(): readonly RosterCat[] {
  return useSyncExternalStore(roster.subscribe, catsRoster, catsRoster);
}
