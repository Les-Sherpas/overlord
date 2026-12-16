import type { Snapshot } from "@overlord/api/client/types.gen";
import { readNotes } from "@overlord/core/notes/lists";
import type { PanelLink } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { NotebookPenIcon } from "lucide-react";
import type { ReactNode } from "react";
import { PageHeader } from "@/components/page/PageHeader";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDock } from "@/features/dock/DockProvider";
import { TableEmpty } from "@/features/table/TableEmpty";
import { DonePins } from "./Done";
import { EMPTY } from "./MarkDone";
import { Pinned } from "./Pinned";

/**
 * `/notes`: the main session's and the workspace jobs' open notes and documents (`readNotes`), the most urgent first,
 * in one reading column, and folded under them what ended lately. A note cites into the main session's chat, a document
 * opens in the dock's Files tab, an artifact in its Artifacts tab; a check ends a pin, Undo from Done opens it again.
 * While the workspace hides its pins the page says how to show them again.
 */
export function NotesPage({
  snapshot,
  project,
  now,
  open,
  hrefOf,
}: {
  readonly snapshot: Snapshot;
  readonly project: string;
  readonly now: number;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
}) {
  const { openFile } = useDock();
  const vocab = snapshot.vocab;
  const notes = readNotes(snapshot);
  let body: ReactNode;
  if (!notes.on) {
    const pinned = word(vocab, "pinned", { many: true, sentence: true });
    body = (
      <TableEmpty
        description={`Show them again with "Show ${pinned}" in the Panel section of the settings.`}
        icon={<NotebookPenIcon />}
        title="Notes are off"
      />
    );
  } else if (notes.open === null) {
    body = (
      <p className={EMPTY} role="alert">
        Can't read the notes right now.
      </p>
    );
  } else {
    body = (
      <div className="flex w-full max-w-3xl min-w-0 flex-col gap-2">
        {notes.open.length === 0 ? (
          <TableEmpty
            description={`Notes and documents the ${word(vocab, "main-session")} pins for you appear here, the most urgent on top.`}
            icon={<NotebookPenIcon />}
            title="Nothing to keep in mind"
          />
        ) : (
          <Pinned now={now} onFile={openFile} pins={notes.open} />
        )}
        <DonePins now={now} pins={notes.done} />
      </div>
    );
  }
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={vocab}>
      <div className="flex min-h-full flex-col gap-4">
        <PageHeader title="Notes" />
        {body}
      </div>
    </WorkspacePage>
  );
}
