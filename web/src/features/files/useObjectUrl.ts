import { useEffect, useState } from "react";

/**
 * An object URL for `blob`, revoked when it changes or the panel closes. The URL is kept with the blob it was made
 * for, so a new blob (or none) never reads the previous blob's revoked URL.
 */
export function useObjectUrl(blob: Blob | null): string | null {
  const [made, setMade] = useState<{ readonly blob: Blob; readonly url: string } | null>(null);
  useEffect(() => {
    if (blob === null) {
      return;
    }
    const url = URL.createObjectURL(blob);
    setMade({ blob, url });
    return () => URL.revokeObjectURL(url);
  }, [blob]);
  return made !== null && made.blob === blob ? made.url : null;
}
