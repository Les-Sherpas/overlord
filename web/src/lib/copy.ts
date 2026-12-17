import { useCallback, useEffect, useState } from "react";
import { postNotice } from "@/lib/notify";
import { clipboardText } from "./copy.i18n";

/** How long a copy control says it copied. */
const COPIED_MS = 1500;

/**
 * Writes `text` to the clipboard, for a caller whose failure notice also covers a page that is not a secure context:
 * there is no clipboard there, and the promise rejects as a refused write does.
 */
export function copyText(text: string): Promise<void> {
  return navigator.clipboard?.writeText(text) ?? Promise.reject(new Error("no clipboard"));
}

/**
 * The page's one copy to the clipboard: `copy(text)` writes it, `copied` holds true for `COPIED_MS` after, and a failed
 * write says `failed` in a pop-up.
 */
export function useCopy(failed: string): {
  readonly copied: boolean;
  readonly copy: (text: string) => void;
} {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) {
      return;
    }
    const timer = setTimeout(() => setCopied(false), COPIED_MS);
    return () => clearTimeout(timer);
  }, [copied]);
  const copy = useCallback(
    (text: string) => {
      void copyText(text).then(
        () => setCopied(true),
        () => postNotice({ area: clipboardText("area"), kind: "error", title: failed }),
      );
    },
    [failed],
  );
  return { copied, copy };
}
