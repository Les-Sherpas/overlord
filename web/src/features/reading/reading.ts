/**
 * The Reading setting's store and its drawing: kept in localStorage like the theme, since a phone and a desk want
 * different sizes, and drawn as `data-reading-*` attributes on `<html>`, which `index.css` turns into the chat's
 * tokens. The defaults draw no attribute. The model is `@overlord/core/reading/reading`.
 */
import {
  DEFAULT_READING,
  parseReading,
  READING_KEY,
  type Reading,
  storedReadingAfter,
} from "@overlord/core/reading/reading";
import { useSyncExternalStore } from "react";
import { readStored, writeStored } from "@/lib/storage";
import { loadReadingFont } from "./fonts";
import { osTextScale } from "./osText";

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

/** The last stored string and what it parsed to: one snapshot per value, as `useSyncExternalStore` needs. */
let cached: { raw: string | null; reading: Reading } = { raw: null, reading: DEFAULT_READING };

export function readingNow(): Reading {
  const raw = readStored(READING_KEY);
  if (raw !== cached.raw) {
    cached = { raw, reading: parseReading(raw) };
  }
  return cached.reading;
}

/** Change some fields; a store that refuses the write (private mode, full) leaves the setting as it was. */
export function setReading(change: Partial<Reading>): void {
  const next = storedReadingAfter(readingNow(), change);
  if (writeStored(READING_KEY, next === null ? null : JSON.stringify(next))) {
    notify();
  }
}

export function resetReading(): void {
  if (writeStored(READING_KEY, null)) {
    notify();
  }
}

export function useReading(): Reading {
  return useSyncExternalStore(subscribe, readingNow, readingNow);
}

/** Draw `reading` on `root`: an attribute per field that differs from its default, the chosen face registered. */
export function applyReading(reading: Reading, root: HTMLElement): void {
  for (const key of Object.keys(DEFAULT_READING) as (keyof Reading)[]) {
    const name = `data-reading-${key}`;
    if (reading[key] === DEFAULT_READING[key]) {
      root.removeAttribute(name);
    } else {
      root.setAttribute(name, reading[key]);
    }
  }
  if (reading.font === "atkinson" || reading.font === "literata") {
    loadReadingFont(reading.font);
  }
}

/** iOS's text size, read again whenever the app comes back to the front: Settings is where it changes. */
function applyOsText(root: HTMLElement): void {
  const scale = osTextScale();
  if (scale === 1) {
    root.style.removeProperty("--os-text-scale");
  } else {
    root.style.setProperty("--os-text-scale", String(scale));
  }
}

let started = false;

/**
 * Draw the stored setting before the first render, so the chat never shows at the default size first, then follow it:
 * a change here, a change in another tab, the OS text size. Once per page.
 */
export function startReading(root: HTMLElement = document.documentElement): void {
  if (started) {
    return;
  }
  started = true;
  applyReading(readingNow(), root);
  applyOsText(root);
  subscribe(() => applyReading(readingNow(), root));
  window.addEventListener("storage", (event) => {
    if (event.key === READING_KEY || event.key === null) {
      notify();
    }
  });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") {
      applyOsText(root);
    }
  });
}
