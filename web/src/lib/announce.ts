import { useCallback, useState } from "react";

/**
 * A polite status region's text, and the way to say something through it: emptied first, then set on the next frame,
 * so the same sentence twice (a row saved again) is said again.
 */
export function useAnnouncer(): readonly [string, (text: string) => void] {
  const [status, setStatus] = useState("");
  const announce = useCallback((text: string) => {
    setStatus("");
    requestAnimationFrame(() => setStatus(text));
  }, []);
  return [status, announce];
}
