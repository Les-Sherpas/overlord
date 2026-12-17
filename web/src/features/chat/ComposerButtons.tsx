import type { PendingCitation } from "@overlord/core/chat/cite";
import type { Dispatch, SetStateAction } from "react";
import { Cited } from "./Cited";
import { composerText } from "./composer.i18n";

/** The excerpts the next message cites, each to comment on or take back out. */
export function CitedList({
  cited,
  setCited,
}: {
  readonly cited: readonly PendingCitation[];
  readonly setCited: Dispatch<SetStateAction<readonly PendingCitation[]>>;
}) {
  if (cited.length === 0) {
    return null;
  }
  return (
    <ul aria-label={composerText("citedNext")} className="flex w-full flex-col gap-2 px-4 pt-3">
      {cited.map((citation) => (
        <li key={citation.id}>
          <Cited
            citation={citation}
            edit={(comment) =>
              setCited((now) => now.map((c) => (c.id === citation.id ? { ...c, comment } : c)))
            }
            remove={() => setCited((now) => now.filter((c) => c.id !== citation.id))}
          />
        </li>
      ))}
    </ul>
  );
}
