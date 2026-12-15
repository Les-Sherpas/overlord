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
import { writeStored } from "@/lib/storage";
import { storedSetting } from "@/lib/storedSetting";

export type ColourThemes = { readonly active: Theme; readonly customs: readonly Theme[] };

const themes = storedSetting([ACTIVE_THEME_KEY, CUSTOM_THEMES_KEY], ([activeRaw, customsRaw]) => {
  const customs = parseCustomThemes(customsRaw ?? null);
  return { active: resolveTheme(activeRaw ?? null, customs), customs };
});
const { notify } = themes;

export function colourThemesNow(): ColourThemes {
  return themes.now();
}

export function useColourThemes(): ColourThemes {
  return useSyncExternalStore(themes.subscribe, colourThemesNow, colourThemesNow);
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
  themes.subscribe(apply);
  themes.followOtherTabs();
  new MutationObserver(apply).observe(root, { attributeFilter: ["class"], attributes: true });
}
