import { cn } from "cn";
import { HintKey } from "./ComposerHint";
import { composerText } from "./composer.i18n";
import { COMPOSER_TEXT } from "./text";

/**
 * omp's proposed next message, drawn over the empty box in the face of its text, one line, with the key that takes it.
 * The layer never takes a pointer, so a tap on the box reaches the box and focuses it. Tab and Right work on a keyboard;
 * a touch screen has neither, so there the line carries a small "Use" button, the only part that takes a tap. The text
 * and the Tab key are aria-hidden (the box's description already speaks the proposal); the button is not, so a screen
 * reader on a touch screen can reach it.
 */
export function GhostText({
  text,
  onAccept,
}: {
  readonly text: string;
  readonly onAccept: () => void;
}) {
  return (
    <div
      className={cn(
        "pointer-events-none absolute inset-x-0 top-0 flex h-[1lh] min-w-0 items-center gap-2",
        COMPOSER_TEXT,
      )}
    >
      <div aria-hidden="true" className="flex min-w-0 items-center gap-2">
        <span className="min-w-0 truncate text-subtle-foreground">{text}</span>
        <HintKey className="shrink-0 pointer-coarse:hidden">{composerText("tabKey")}</HintKey>
      </div>
      <button
        aria-label={composerText("useSuggested", { text })}
        className="ml-auto hidden h-11 shrink-0 items-center px-1 pointer-coarse:pointer-events-auto pointer-coarse:inline-flex"
        onClick={onAccept}
        tabIndex={-1}
        type="button"
      >
        <span
          aria-hidden="true"
          className="rounded-md border border-border bg-background px-2 py-0.5 text-foreground text-xs"
        >
          {composerText("use")}
        </span>
      </button>
    </div>
  );
}
