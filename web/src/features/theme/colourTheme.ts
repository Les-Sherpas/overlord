/**
 * The colour theme setting's store and its drawing: kept in localStorage like the Reading setting (the model is
 * `@overlord/core/theme/themeStore`), drawn as inline custom properties on `<html>` for the active scheme, which outrank
 * the stylesheet's `:root` and `.dark` blocks. The default theme draws nothing: the stylesheet as built is blue.
 * `public/theme.js` draws the same properties before the first paint from the cache this store keeps.
 */
import { DEFAULT_THEME_ID } from "@overlord/core/theme/builtins";
import {
  ACTIVE_THEME_KEY,
  APPLIED_THEME_KEY,
  appliedThemeCache,
  CUSTOM_THEMES_KEY,
  customsWith,
  customsWithout,
  parseCustomThemes,
  resolveTheme,
  serialiseCustomThemes,
  themeProperties,
} from "@overlord/core/theme/themeStore";
import { THEME_TOKENS, type Theme } from "@overlord/core/theme/themeTokens";
import { useSyncExternalStore } from "react";
import { readStored, writeStored } from "@/lib/storage";

export type ColourThemes = { readonly active: Theme; readonly customs: readonly Theme[] };

const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of listeners) {
    listener();
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The last stored strings and what they read as: one snapshot per value, as `useSyncExternalStore` needs. */
let cached: { activeRaw: string | null; customsRaw: string | null; themes: ColourThemes } | null =
  null;

export function colourThemesNow(): ColourThemes {
  const activeRaw = readStored(ACTIVE_THEME_KEY);
  const customsRaw = readStored(CUSTOM_THEMES_KEY);
  if (cached === null || cached.activeRaw !== activeRaw || cached.customsRaw !== customsRaw) {
    const customs = parseCustomThemes(customsRaw);
    cached = {
      activeRaw,
      customsRaw,
      themes: { active: resolveTheme(activeRaw, customs), customs },
    };
  }
  return cached.themes;
}

export function useColourThemes(): ColourThemes {
  return useSyncExternalStore(subscribe, colourThemesNow, colourThemesNow);
}

function writeActive(id: string): boolean {
  return writeStored(ACTIVE_THEME_KEY, id === DEFAULT_THEME_ID ? null : id);
}

/** Make the theme with this id the active one; an id that names none leaves the setting as it was. */
export function selectColourTheme(id: string): void {
  const { customs } = colourThemesNow();
  if (resolveTheme(id, customs).id === id && writeActive(id)) {
    notify();
  }
}

/** Why a theme could not be kept: the limit of custom themes, or a browser store that refused the write. */
export type KeepRefusal = "full" | "storage";

/** Keep `theme` as a custom theme (in the place of one of its name) and make it the active one. */
export function keepColourTheme(theme: Theme): KeepRefusal | null {
  const next = customsWith(colourThemesNow().customs, theme);
  if (next === null) {
    return "full";
  }
  if (!writeStored(CUSTOM_THEMES_KEY, serialiseCustomThemes(next)) || !writeActive(theme.id)) {
    return "storage";
  }
  notify();
  return null;
}

/** Remove a custom theme; the page goes back to the default if it was the active one. */
export function removeColourTheme(id: string): void {
  const { active, customs } = colourThemesNow();
  const next = customsWithout(customs, id);
  if (
    next.length === customs.length ||
    !writeStored(CUSTOM_THEMES_KEY, serialiseCustomThemes(next))
  ) {
    return;
  }
  if (active.id === id) {
    writeActive(DEFAULT_THEME_ID);
  }
  notify();
}

const PROPERTIES = THEME_TOKENS.map((token) => `--${token}`);

/** Draw `theme` on `root` in the scheme the page shows now, and keep what `theme.js` draws before first paint. */
export function applyColourTheme(theme: Theme, root: HTMLElement): void {
  for (const name of PROPERTIES) {
    root.style.removeProperty(name);
  }
  if (theme.id !== DEFAULT_THEME_ID) {
    const scheme = root.classList.contains("dark") ? "dark" : "light";
    for (const [name, value] of themeProperties(theme, scheme)) {
      root.style.setProperty(name, value);
    }
  }
  writeStored(APPLIED_THEME_KEY, appliedThemeCache(theme));
}

let started = false;

/**
 * Draw the stored theme before the first render, then follow it: a change here, a change in another tab, and the page
 * switching between light and dark, which swaps the colours it needs. Once per page.
 */
export function startColourTheme(root: HTMLElement = document.documentElement): void {
  if (started) {
    return;
  }
  started = true;
  const apply = () => applyColourTheme(colourThemesNow().active, root);
  apply();
  subscribe(apply);
  window.addEventListener("storage", (event) => {
    if (event.key === ACTIVE_THEME_KEY || event.key === CUSTOM_THEMES_KEY || event.key === null) {
      notify();
    }
  });
  new MutationObserver(apply).observe(root, { attributeFilter: ["class"], attributes: true });
}
