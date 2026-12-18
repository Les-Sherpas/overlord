import type { PendingCitation } from "@overlord/core/chat/cite";
import { type Dispatch, type SetStateAction, useEffect, useRef } from "react";
import { Cited } from "./Cited";

/** The excerpts the next message cites, each one to take back out. */
export function CitedList({
  cited,
  setCited,
}: {
  readonly cited: readonly PendingCitation[];
  readonly setCited: Dispatch<SetStateAction<readonly PendingCitation[]>>;
}) {
  const seen = useRef(new Set(cited.map((c) => c.id)));
  const fresh = new Set(cited.filter((c) => !seen.current.has(c.id)).map((c) => c.id));
  useEffect(() => {
    seen.current = new Set(cited.map((c) => c.id));
  }, [cited]);
  if (cited.length === 0) {
    return null;
  }
  return (
    <ul
      aria-label="Cited in the next message"
      className="flex max-h-[20dvh] min-h-0 w-full flex-col gap-2 overflow-y-auto px-4 pt-3"
    >
      {cited.map((citation) => (
        <li key={citation.id}>
          <Cited
            citation={citation}
            focusNote={fresh.has(citation.id)}
            onComment={(comment) =>
              setCited((now) => now.map((c) => (c.id === citation.id ? { ...c, comment } : c)))
            }
            remove={() => setCited((now) => now.filter((c) => c.id !== citation.id))}
          />
        </li>
      ))}
    </ul>
  );
}
