/**
 * The language the panel's own text is in (`panel.language`, which overlordd answers in the snapshot's `language`):
 * one module-level value every catalogue (`messages`), date and number reads at call time. The app redraws its whole
 * tree when it changes, so a text read during a render is always in the current language.
 */
import { useSyncExternalStore } from "react";

export type Language = "en" | "fr";

export const LANGUAGES: readonly Language[] = ["en", "fr"];

let current: Language = "en";
const listeners = new Set<() => void>();

/** Whether `value` names a language the panel speaks. */
export function isLanguage(value: unknown): value is Language {
  return value === "en" || value === "fr";
}

export function currentLanguage(): Language {
  return current;
}

/** Makes `language` the current one and tells every subscriber; the same language again tells none. */
export function setLanguage(language: Language): void {
  if (language === current) {
    return;
  }
  current = language;
  for (const listener of listeners) {
    listener();
  }
}

/**
 * What `read` returns with `language` as the current one, the current one back after: text a session or an agent reads
 * (a citation, a message to the main session) is built in English whatever the panel shows. Tells no subscriber.
 */
export function inLanguage<T>(language: Language, read: () => T): T {
  const was = current;
  current = language;
  try {
    return read();
  } finally {
    current = was;
  }
}

export function subscribeLanguage(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The current language, redrawing the caller when it changes. */
export function useLanguage(): Language {
  return useSyncExternalStore(subscribeLanguage, currentLanguage, currentLanguage);
}

/**
 * The locale every date, time, number and list is formatted in: the current language's (`en`, `fr-FR`), never the
 * browser's, so a date reads in the same language as the words around it.
 */
export function locale(): "en" | "fr-FR" {
  return current === "fr" ? "fr-FR" : "en";
}
