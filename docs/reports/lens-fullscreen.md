# Lens full screen

A chat lens opens full screen from its header button or from a plain click on its content, and closes on Esc, the close button or the browser's back; focus returns to the header button.

Screenshots (Storybook `Organisms/Chat/LensMessage`, synthetic lens): `lens-fullscreen/before-*.png` (no button), `after-inline-*.png` (button in the header), `after-fullscreen-*.png`, `after-phone.png` (390 px wide).

Click path: the frame's own script (`OPEN_SCRIPT`, `packages/core/src/lenses/frame.ts`) posts `overlord-lens-open` to the host over the existing postMessage bridge when a primary-button click is left alone by the lens (not `defaultPrevented`), lands on no interactive element (`LENS_INTERACTIVE`, or a `cursor:pointer` one), did not move more than 4 px since the press and left no text selection. The frame CSP is unchanged. Esc pressed inside the frame never reaches the page, so the script posts `overlord-lens-escape` for the dialog to close.
