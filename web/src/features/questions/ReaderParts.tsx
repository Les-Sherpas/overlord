import { CheckIcon, CopyIcon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import type { ReaderControls } from "@/features/readers/ReaderPush";
import { useCopy } from "@/lib/copy";
import type { HeldAnswers } from "./useHeldAnswers";

/** What a reader needs from the tab around it. */
export type ReaderContext = {
  readonly now: number;
  readonly project: string;
  readonly answers: HeldAnswers;
};

/** The tone boxes of the reader: the urgent reason, a stale warning. Prose width, never wider. */
export const BOX = "max-w-[68ch] rounded-md border p-3 text-sm text-pretty";

/** "Copy my draft": what the owner typed, kept until they move on, for an entry that was settled elsewhere. */
function CopyDraft({ text }: { readonly text: () => string }) {
  const { copied, copy } = useCopy("Couldn't copy your draft");
  return (
    <Button onClick={() => copy(text())} size="dense" type="button" variant="outline">
      {copied ? <CheckIcon aria-hidden="true" /> : <CopyIcon aria-hidden="true" />}
      {copied ? "Copied" : "Copy my draft"}
    </Button>
  );
}

/** An entry settled elsewhere keeps Next and, if it had a draft, a way to copy it. */
export function GoneActions({
  controls,
  text,
}: {
  readonly controls: ReaderControls;
  readonly text?: () => string;
}) {
  return (
    <>
      <Button data-reader-primary onClick={controls.advance} size="dense" type="button">
        Next question ↓
      </Button>
      {text === undefined ? null : <CopyDraft text={text} />}
    </>
  );
}
