import type { Pick } from "@overlord/core/artifacts/useCiting";
import { cn } from "cn";
import { TextQuoteIcon } from "lucide-react";
import type { CSSProperties } from "react";
import { CommentField } from "@/components/cite/CommentField";
import {
  BUTTON_ROOM,
  CLIP,
  clamp,
  FIELD_ROOM,
  FIELD_WIDTH,
  FRAME_MARGIN,
  fieldWidth,
} from "@/components/cite/geometry";
import { Button } from "@/components/ui/button";
import { artifactsText } from "./artifacts.i18n";

/** The button that offers the chat, centred on its width: wider than Cite. */
const OFFER_BUTTON_WIDTH = 200;
/** Between a popover and the part it is about, and between a popover and the frame's edge. */
const GAP = 6;

/** The authoring session's chat when it is not mounted: where the cited part cannot go yet, and the way to it. */
export type ChatToOpen = { readonly session: string; readonly open: () => void };

/**
 * Where a popover of `room` px stands for a part spanning `top` to `bottom` in a frame `height` tall: under the visible
 * part of it when that fits, else above it, else inside the frame at its bottom edge, so a part taller than the frame or
 * clipped by its edge never takes the popover out of the frame with it.
 */
export function stand(top: number, bottom: number, height: number, room: number): CSSProperties {
  if (height <= 0) {
    return { top: bottom + GAP };
  }
  const from = Math.max(top, 0);
  const to = Math.min(bottom, height);
  if (height - to >= room) {
    return { top: to + GAP };
  }
  if (from >= room) {
    return { bottom: height - from + GAP };
  }
  return { bottom: Math.min(Math.max(height - to + GAP, GAP), Math.max(height - room - GAP, GAP)) };
}

/**
 * What a pick in the artifact's page opens, over the frame (`CiteSelection`'s look, at `--z-pane-popover`, clipped to
 * the frame's box so it never draws past the panel): a Cite button under a selection, which becomes the comment field
 * when pressed, and the field itself for a cited element. Save puts the part in the composer with the comment (none when
 * left empty); Cancel, or Escape, drops it. With a `chat` to open (the session's chat is not mounted) the button, or the
 * field, is replaced by that offer, the pick kept: the dock keeps this panel across the page change. The popover follows
 * the text as the page scrolls and hides while the text is out of view, its draft kept. Its Escape stops here: the dock's
 * Escape (Full screen) is not this one.
 */
export function ArtifactCite({
  pick,
  chat,
  onWrite,
  onCancel,
  onDraft,
  onSave,
}: {
  readonly pick: Pick;
  readonly chat: ChatToOpen | null;
  readonly onWrite: () => void;
  readonly onCancel: () => void;
  readonly onDraft: (text: string) => void;
  readonly onSave: (comment: string) => void;
}) {
  const { frame, picked } = pick;
  const width = frame.width > 0 ? frame.width : FIELD_WIDTH + 2 * FRAME_MARGIN;
  const top = picked.rect.y + pick.at.y - pick.now.y;
  const bottom = top + picked.rect.height;
  const centre = picked.rect.x + picked.rect.width / 2 + pick.at.x - pick.now.x;
  const away = frame.height > 0 && (bottom < 0 || top > frame.height);
  if (pick.writing) {
    return (
      <div className={CLIP}>
        {/* biome-ignore lint/a11y/noStaticElementInteractions: only keeps Escape here, from the dock; the controls inside are the interactive ones. */}
        <div
          className={cn(
            "pointer-events-auto absolute -translate-x-1/2 rounded-lg bg-popover p-2 text-popover-foreground shadow-md ring-1 ring-foreground/10",
            away && "invisible",
          )}
          inert={away}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              if (chat !== null) {
                onCancel();
              }
            }
          }}
          style={{
            left: clamp(centre, FIELD_WIDTH, width),
            width: fieldWidth(width),
            ...stand(top, bottom, frame.height, FIELD_ROOM),
          }}
        >
          {chat === null ? (
            <CommentField
              label={artifactsText("commentCited")}
              onCancel={onCancel}
              onDraft={onDraft}
              onSave={onSave}
              placeholder={artifactsText(
                pick.kind === "element" ? "commentElement" : "commentExcerpt",
              )}
            />
          ) : (
            <fieldset
              aria-label={artifactsText("chat", { session: chat.session })}
              className="m-0 flex min-w-0 flex-col gap-2 p-0"
            >
              <p className="text-sm">{artifactsText("chatClosed", { session: chat.session })}</p>
              <div className="flex justify-end gap-1.5">
                <Button onClick={onCancel} size="xs" variant="ghost">
                  {artifactsText("cancel")}
                </Button>
                <Button autoFocus onClick={chat.open} size="xs">
                  {artifactsText("openChat", { session: chat.session })}
                </Button>
              </div>
            </fieldset>
          )}
        </div>
      </div>
    );
  }
  return (
    <div className={CLIP}>
      <Button
        className={cn(
          "pointer-events-auto absolute -translate-x-1/2 shadow-md pointer-coarse:h-11",
          away && "invisible",
        )}
        inert={away}
        onClick={chat === null ? onWrite : chat.open}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onCancel();
          }
        }}
        size="sm"
        style={{
          left: clamp(centre, chat === null ? 80 : OFFER_BUTTON_WIDTH, width),
          ...stand(top, bottom, frame.height, BUTTON_ROOM),
        }}
        variant="outline"
      >
        <TextQuoteIcon aria-hidden="true" />
        {chat === null
          ? artifactsText("cite")
          : artifactsText("openChatToCite", { session: chat.session })}
      </Button>
    </div>
  );
}
