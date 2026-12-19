# Dock: smooth Motion transitions

Every move in the right dock was a hard cut. Each one now moves on Motion with the house tokens (`packages/core/src/tokens/motion.ts`), and a reader who asked for less motion keeps the fades only.

## Motion thesis

- **Focal moment:** the push from a Questions or Blockers row into its reader. The list recedes 16px to the left and fades out (100ms); the reader travels 40px in from the right (240ms, `--ease-out`) and fades in once the list is gone (a fade-through, so two texts never overlap). Back plays it in reverse, the list at its scroll, and the row just read takes the 1.2s accent tint.
- **Continuity:** ↑ ↓ in the reader move on the Y axis (the next item rises 8px from below, the previous drops from above) and the "N of M" digits roll. Switching dock tabs fades the body through with an 8px shift in the strip's direction while the underline travels between tabs (`layoutId`, the layout spring). A tab that opens fades into the strip, one that closes fades out of the flow and the tabs after it glide over.
- **Feedback:** a row that resolves fades out while the rows below close up, one that arrives opens its gap and fades in, the last one leaving fades the list out and the empty state in. Dashboard cards that come or go fade and the others glide to their new cells (`layout="position"`: position only, no stretched content).
- **Budget:** transforms and opacity only, except the existing list-row height collapse. Bodies of hidden tabs stay mounted (scroll, files and frames kept); the surface leaving is out of the flow, inert and `aria-hidden` while it fades. The chat column never moves.

## Recordings

The same script drives the main branch's Storybook and this branch's: Dashboard tab, Questions tab, open the second row, ↓ ↓ ↑, Esc, Delete on the Questions tab. Synthetic fixtures only.

| | Before (main) | After |
|---|---|---|
| Dock: tabs, push, ↑ ↓, back, close | [before-dock.webm](dock-motion-transitions/before-dock.webm) | [after-dock.webm](dock-motion-transitions/after-dock.webm) |
| Same, reduced motion | | [after-dock-reduced.webm](dock-motion-transitions/after-dock-reduced.webm) |
| Last row answered elsewhere → empty state | [before-empty.webm](dock-motion-transitions/before-empty.webm) | [after-empty.webm](dock-motion-transitions/after-empty.webm) |

Frames of the after recording (left to right, top to bottom):

- Tab switch, Questions → Dashboard: ![Tab switch](dock-motion-transitions/filmstrip-tab-switch.png)
- Push, list → reader: ![Push](dock-motion-transitions/filmstrip-push.png)
- ↓ to the next item: ![Next item](dock-motion-transitions/filmstrip-next.png)
- Back, the row just read tinted: ![Back](dock-motion-transitions/filmstrip-back.png)
- Push under reduced motion, fades only: ![Push, reduced motion](dock-motion-transitions/filmstrip-push-reduced.png)

## Stories

- `Templates/Dock/DockTransitions`: `Open` (drive it by hand), `TabSwitch`, `Push`, `CloseTab`.
- `Organisms/Readers/ReaderPush`: `PushAndBack`, `StepThrough`, `RowResolves`, `LastRowResolves`.
- `Organisms/Dashboard/Dashboard`: `Reflow` (a card moved with its grip's arrow keys, the others glide).
