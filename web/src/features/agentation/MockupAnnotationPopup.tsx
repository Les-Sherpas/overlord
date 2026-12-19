import { messageOf } from "@overlord/api/errors";
import { AnnotationPopupCSS } from "agentation";
import { useCallback } from "react";
import { postFailure } from "@/lib/notify";
import { useScheme } from "@/lib/useScheme";
import { endpointFor, postMockupAnnotation } from "./agentationClient";
import type { MockupPick } from "./MockupAnnotator";

/** Room Agentation's popup needs: its width, and the height under the picked element it opens in. */
const POPUP_HALF_WIDTH = 160;
const POPUP_HEIGHT = 200;

/**
 * The comment popup of a mockup's picked element: Agentation's own `AnnotationPopupCSS`, fixed at the element's box in
 * the window (centred under it, above it when there is no room below). Submit posts the annotation for `page` through
 * the proxy; a failure is a notice. `onDone` closes it either way.
 */
export function MockupAnnotationPopup({
  page,
  pick,
  project,
  onDone,
}: {
  readonly page: string;
  readonly pick: MockupPick;
  readonly project: string;
  readonly onDone: () => void;
}) {
  const scheme = useScheme();
  const { frameRect, picked } = pick;
  const top = frameRect.y + picked.rect.y;
  const left = Math.max(
    POPUP_HALF_WIDTH,
    Math.min(
      window.innerWidth - POPUP_HALF_WIDTH,
      frameRect.x + picked.rect.x + picked.rect.width / 2,
    ),
  );
  const below = top + picked.rect.height + 8;
  const fitsBelow = below + POPUP_HEIGHT < window.innerHeight;
  const submit = useCallback(
    (comment: string) => {
      postMockupAnnotation({
        comment,
        endpoint: endpointFor(project),
        frameRect,
        page,
        picked,
      }).catch((thrown) =>
        postFailure("The annotation couldn't be sent", messageOf(thrown), { area: "Agentation" }),
      );
      onDone();
    },
    [frameRect, onDone, page, picked, project],
  );
  return (
    <AnnotationPopupCSS
      element={picked.tag}
      lightMode={scheme !== "dark"}
      onCancel={onDone}
      onSubmit={submit}
      {...(picked.text === "" ? {} : { selectedText: picked.text.slice(0, 200) })}
      style={
        fitsBelow
          ? { left, top: below }
          : { bottom: Math.max(8, window.innerHeight - top + 8), left }
      }
    />
  );
}
