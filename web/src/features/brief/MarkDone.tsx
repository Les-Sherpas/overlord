import type { PinView } from "@overlord/api/client/types.gen";
import { excerpt } from "@overlord/core/brief/lists";
import { markPinDone } from "@overlord/core/brief/markDone";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { usePanel } from "@overlord/core/panel/context";
import { CheckIcon } from "lucide-react";
import { useAnimatedList } from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";

/** A Brief list: one card under the other; each `li` carries its own 4px of gap. */
export const LIST = "flex flex-col";

/** What a tab says while it lists nothing, or can't read what it would list. */
export const EMPTY = "py-2 text-sm text-muted-foreground";

/** A pin's check (`markPinDone`): the row fades out and the ones below close up; Undo opens the gap and tints it as it returns. */
export function MarkDone({ pin }: { readonly pin: PinView }) {
  const { act, project } = usePanel();
  const motion = useAnimatedList();
  return (
    <Button
      aria-label={`Mark done: ${excerpt(plainLine(pin.title))}`}
      className="shrink-0 text-subtle-foreground"
      onClick={() => act(markPinDone(pin, project, motion))}
      size="icon-sm"
      title="Mark done"
      variant="ghost"
    >
      <CheckIcon aria-hidden="true" />
    </Button>
  );
}
