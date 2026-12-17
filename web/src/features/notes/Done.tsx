import type { EndedPin } from "@overlord/api/client/types.gen";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { endedLabel, excerpt, undoable } from "@overlord/core/notes/lists";
import { reopenPin } from "@overlord/core/notes/reopenPin";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { ChevronRightIcon, Undo2Icon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { LIST, NOTE_FOCUS } from "./MarkDone";
import { notesUiText } from "./notes.i18n";

/** One pin that ended: its title, why it ended, when, and Undo while reopening it makes sense. */
function DoneRow({ pin, now }: { readonly pin: EndedPin; readonly now: number }) {
  const { act, project, vocab } = usePanel();
  return (
    <li className="py-1">
      <div className="flex items-start gap-2 rounded-lg border border-border bg-card p-2">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="text-sm font-medium text-foreground [overflow-wrap:anywhere]">
            {pin.title}
          </span>
          <p
            className="text-xs leading-relaxed text-muted-foreground [overflow-wrap:anywhere]"
            data-slot="ended-why"
          >
            {endedLabel(pin, vocab)}
          </p>
          {pin.done === null ? null : (
            <p className="text-2xs text-muted-foreground tabular-nums">
              {notesUiText("ended", { ago: agoPast(pin.done, now) })}
            </p>
          )}
        </div>
        {undoable(pin, now) ? (
          <Button
            aria-label={notesUiText("undoReopen", { title: excerpt(plainLine(pin.title)) })}
            className="shrink-0 text-muted-foreground"
            onClick={() => act(reopenPin(pin, project))}
            size="xs"
            variant="ghost"
          >
            <Undo2Icon aria-hidden="true" />
            {notesUiText("undo")}
          </Button>
        ) : null}
      </div>
    </li>
  );
}

/**
 * The notes and documents that ended in the last week, folded under the open ones so the list above holds only what is
 * left to do: each with why it ended (its ticket or pull request, its expiry, marked done) and when. Undo opens one
 * again while that makes sense.
 */
export function DonePins({
  pins,
  now,
}: {
  readonly pins: readonly EndedPin[];
  readonly now: number;
}) {
  const [open, setOpen] = useState(false);
  if (pins.length === 0) {
    return null;
  }
  return (
    <Collapsible onOpenChange={setOpen} open={open}>
      <CollapsibleTrigger
        className={`flex min-h-6 items-center gap-1 px-1 text-xs text-muted-foreground hover:text-foreground pointer-coarse:min-h-11 ${NOTE_FOCUS}`}
      >
        <ChevronRightIcon
          aria-hidden="true"
          className={`size-4 transition-transform motion-reduce:transition-none ${open ? "rotate-90" : ""}`}
        />
        {notesUiText("done")} <span className="tabular-nums">{pins.length}</span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <ul className={LIST}>
          {pins.map((pin) => (
            <DoneRow key={pin.id} now={now} pin={pin} />
          ))}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  );
}
