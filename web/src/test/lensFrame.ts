import { LENS_DOCUMENT, LENS_FRAME_URL, LENS_READY } from "@overlord/core/lenses/frame";
import { act } from "@testing-library/react";
import { vi } from "vitest";

/**
 * The document a lens frame is handed, as the browser would hand it: the shell at `LENS_FRAME_URL` (which jsdom does
 * not load) says it is ready, and the host posts the lens's document back to it. Throws when the frame does not load
 * the shell or the host posts no document.
 */
export function lensDocumentOf(frame: HTMLIFrameElement): string {
  if (frame.getAttribute("src") !== LENS_FRAME_URL) {
    throw new Error(`the lens frame loads ${frame.getAttribute("src")}, not ${LENS_FRAME_URL}`);
  }
  const shell = frame.contentWindow;
  if (shell === null) {
    throw new Error("the lens frame has no window");
  }
  const posted = vi.spyOn(shell, "postMessage");
  act(() => {
    window.dispatchEvent(
      new MessageEvent("message", { data: { kind: LENS_READY }, source: shell }),
    );
  });
  const handed = posted.mock.calls
    .map(([data]: [unknown, ...unknown[]]) => data)
    .find(
      (data) =>
        typeof data === "object" && data !== null && "kind" in data && data.kind === LENS_DOCUMENT,
    );
  posted.mockRestore();
  if (typeof handed !== "object" || handed === null || !("html" in handed)) {
    throw new Error("the host handed the ready shell no lens document");
  }
  const { html } = handed;
  if (typeof html !== "string") {
    throw new Error(`the lens document is a ${typeof html}, not a string`);
  }
  return html;
}
