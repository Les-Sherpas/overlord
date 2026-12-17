import type { Pick } from "@overlord/core/artifacts/useCiting";
import { cn } from "cn";
import { TextQuoteIcon } from "lucide-react";
import type { CSSProperties } from "react";
import { BUTTON_ROOM, CLIP, clamp, FRAME_MARGIN } from "@/components/cite/geometry";
import { Button } from "@/components/ui/button";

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
 * What a pick in the artifact's page offers, over the frame (`CiteSelection`'s look, at `--z-pane-popover`, clipped to
 * the frame's box so it never draws past the panel): a Cite button under the selection or the cited element. Pressing
 * it puts the part in the composer at once, which takes the focus; Escape drops the pick. With a `chat` to open (the
 * session's chat is not mounted) the button is that offer instead, the pick kept: the dock keeps this panel across the
 * page change. The buttons stand in one row (`actions`), so another can sit beside Cite. The button follows the text as
 * the page scrolls and hides while the text is out of view. Its Escape stops here: the dock's Escape (Full screen) is not
 * this one.
 */
export function ArtifactCite({
  pick,
  chat,
  onCancel,
  onCite,
}: {
  readonly pick: Pick;
  readonly chat: ChatToOpen | null;
  readonly onCancel: () => void;
  readonly onCite: () => void;
}) {
  const { frame, picked } = pick;
  const width = frame.width > 0 ? frame.width : OFFER_BUTTON_WIDTH + 2 * FRAME_MARGIN;
  const top = picked.rect.y + pick.at.y - pick.now.y;
  const bottom = top + picked.rect.height;
  const centre = picked.rect.x + picked.rect.width / 2 + pick.at.x - pick.now.x;
  const away = frame.height > 0 && (bottom < 0 || top > frame.height);
  return (
    <div className={CLIP}>
      <div
        className={cn(
          "pointer-events-auto absolute -translate-x-1/2 shadow-md pointer-coarse:h-11",
          away && "invisible",
        )}
        data-slot="cite-actions"
        inert={away}
        style={{
          left: clamp(centre, chat === null ? 80 : OFFER_BUTTON_WIDTH, width),
          ...stand(top, bottom, frame.height, BUTTON_ROOM),
        }}
      >
        <Button
          className="shadow-md pointer-coarse:h-11"
          onClick={chat === null ? onCite : chat.open}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              onCancel();
            }
          }}
          size="sm"
          variant="outline"
        >
          <TextQuoteIcon aria-hidden="true" />
          {chat === null ? "Cite" : `Open ${chat.session}'s chat to cite`}
        </Button>
      </div>
    </div>
  );
}
