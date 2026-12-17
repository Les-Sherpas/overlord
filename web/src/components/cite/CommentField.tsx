import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { kitText } from "../kit.i18n";

/**
 * A comment on a cited excerpt, being written: one line growing to a few, focused at once. Enter or Save keeps it,
 * Shift+Enter breaks the line, Esc or Cancel drops the edit. An empty comment saves as none. `onDraft` hears the text
 * as it is typed, for a host that must not drop a draft.
 */
export function CommentField({
  initial = "",
  label,
  onCancel,
  onDraft,
  onSave,
  placeholder,
}: {
  readonly initial?: string;
  readonly label: string;
  readonly onCancel: () => void;
  readonly onDraft?: (text: string) => void;
  readonly onSave: (comment: string) => void;
  readonly placeholder?: string;
}) {
  const [text, setText] = useState(initial);
  return (
    <div className="flex flex-col gap-1.5">
      <Textarea
        aria-label={label}
        autoFocus
        className="max-h-32 min-h-0 resize-none px-2.5 py-1.5 text-sm"
        onChange={(event) => {
          setText(event.target.value);
          onDraft?.(event.target.value);
        }}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onCancel();
          } else if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            onSave(text.trim());
          }
        }}
        placeholder={placeholder ?? kitText("commentPlaceholder")}
        rows={1}
        value={text}
      />
      <div className="flex justify-end gap-1.5">
        <Button onClick={onCancel} size="xs" variant="ghost">
          {kitText("cancel")}
        </Button>
        <Button onClick={() => onSave(text.trim())} size="xs">
          {kitText("save")}
        </Button>
      </div>
    </div>
  );
}
