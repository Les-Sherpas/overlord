import { CheckIcon, CopyIcon } from "lucide-react";
import { useCopy } from "@/lib/copy";
import { kitText } from "./kit.i18n";

/**
 * A short value (a ticket's id, a merge slot's number) drawn in monospace as a button that copies it: a copy mark
 * shows on hover or focus, a check once copied, and a polite live region says so. The click stops here, so a clickable
 * row around it does not also open. `shown` is the text drawn when it must be shorter than what the button copies.
 */
export function CopyText({
  text,
  label,
  shown,
}: {
  readonly text: string;
  readonly label: string;
  readonly shown?: string | undefined;
}) {
  const { copied, copy } = useCopy(kitText("copyFailed", { label }));
  return (
    <>
      <button
        aria-label={kitText("copyValue", { label, text })}
        className="group/copy -mx-1 inline-flex cursor-copy items-center gap-1 rounded-sm px-1 py-0.5 font-mono text-xs text-subtle-foreground outline-none hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring pointer-coarse:min-h-11"
        onClick={(event) => {
          event.stopPropagation();
          copy(text);
        }}
        title={copied ? kitText("copied") : kitText("copyLabel", { label })}
        type="button"
      >
        {shown ?? text}
        {copied ? (
          <CheckIcon aria-hidden="true" className="size-3 shrink-0" />
        ) : (
          <CopyIcon
            aria-hidden="true"
            className="size-3 shrink-0 opacity-0 group-hover/copy:opacity-100 group-focus-visible/copy:opacity-100"
          />
        )}
      </button>
      <span aria-live="polite" className="sr-only">
        {copied ? kitText("copiedValue", { label, text }) : ""}
      </span>
    </>
  );
}
