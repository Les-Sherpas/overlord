import { snapshotQuery } from "@overlord/api/snapshot";
import {
  currentLanguage,
  isLanguage,
  setLanguage,
  subscribeLanguage,
  useLanguage,
} from "@overlord/core/i18n/language";
import { useQuery } from "@tanstack/react-query";
import { Fragment, type ReactNode, useEffect } from "react";
import { readStored, writeStored } from "@/lib/storage";

/** Where this browser keeps the last language overlordd answered, so the login page and the first paint use it. */
const LANGUAGE_KEY = "overlord-language";

/**
 * Starts the panel in the language this browser last read, then keeps it, and the page's `lang`, in step with every
 * change.
 */
export function startLanguage(): void {
  const stored = readStored(LANGUAGE_KEY);
  if (isLanguage(stored)) {
    setLanguage(stored);
  }
  const follow = () => {
    document.documentElement.lang = currentLanguage();
    writeStored(LANGUAGE_KEY, currentLanguage());
  };
  follow();
  subscribeLanguage(follow);
}

/** Takes the language the workspace's snapshot answers (`panel.language`) as the panel's, at once and on each change. */
export function useFollowPanelLanguage(project: string): void {
  const language = useQuery({
    ...snapshotQuery(project),
    select: (snapshot) => snapshot.language,
  }).data;
  useEffect(() => {
    if (language !== undefined) {
      setLanguage(language);
    }
  }, [language]);
}

/**
 * `children` drawn again whole when the panel's language changes: every text is read during a render, so a fresh tree
 * reads all of them in the new language. Reads stay cached, so nothing is fetched again.
 */
export function LanguageTree({ children }: { readonly children: ReactNode }) {
  return <Fragment key={useLanguage()}>{children}</Fragment>;
}
