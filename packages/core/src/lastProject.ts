import type { StringStore } from "./stringStore";

/** Where the last workspace opened is kept, so a bare `/` (the installed app's start, a shortcut) reopens it. */
const LAST_PROJECT = "overlord-project";

/** The workspace a page without `project` opens: the last one `store` kept, else `fallback` (the build's default). */
export function lastProject(store: StringStore, fallback: string): string {
  return store.read(LAST_PROJECT) ?? fallback;
}

/** Keep `project` as the one a bare `/` opens; a store that refuses leaves `/` on the default workspace. */
export function rememberProject(store: StringStore, project: string): void {
  store.write(LAST_PROJECT, project);
}
