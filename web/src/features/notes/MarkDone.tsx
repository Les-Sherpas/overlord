import type { PinView } from "@overlord/api/client/types.gen";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { excerpt } from "@overlord/core/notes/lists";
import { markPinDone } from "@overlord/core/notes/markDone";
import { usePanel } from "@overlord/core/panel/context";
import { CheckIcon } from "lucide-react";
import { useAnimatedList } from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";
import { notesUiText } from "./notes.i18n";

/** A list of notes: one card under the other; each `li` carries its own 4px of gap. */
export const LIST = "flex flex-col";

/** What the page says when it can't read what it would list. */
export const EMPTY = "py-2 text-sm text-muted-foreground";

/** A note's own controls' focus: the house solid 2px outline in the ring colour, offset by 2px. */
export const NOTE_FOCUS =
  "rounded-md outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring";

/**
 * A pin's check (`markPinDone`), borderless and in the subtle tone so it never outweighs the title: the row fades out and
 * the ones below close up; Undo opens the gap and tints it as it returns.
 */
export function MarkDone({ pin }: { readonly pin: PinView }) {
  const { act, project } = usePanel();
  const motion = useAnimatedList();
  return (
    <Button
      aria-label={notesUiText("markDoneLabel", { title: excerpt(plainLine(pin.title)) })}
      className="shrink-0 border-transparent bg-transparent text-subtle-foreground"
      data-slot="mark-done"
      onClick={() => act(markPinDone(pin, project, motion))}
      size="icon-sm"
      title={notesUiText("markDone")}
      variant="ghost"
    >
      <CheckIcon aria-hidden="true" />
    </Button>
  );
}
