import { useCallback, useEffect, useState } from "react";
import { postNotice } from "@/features/notify/notify";

/** How long a copy control says it copied. */
export const COPIED_MS = 1500;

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
      void navigator.clipboard.writeText(text).then(
        () => setCopied(true),
        () => postNotice({ area: "Clipboard", kind: "error", title: failed }),
      );
    },
    [failed],
  );
  return { copied, copy };
}
