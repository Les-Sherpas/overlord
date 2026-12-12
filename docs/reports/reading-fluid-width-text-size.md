# Reading: Fluid width, XS text size, the prompt follows the text size

Settings → Reading changes:

- **Text size** gains XS under S: XS | S | M | L | XL. XS is 14 px / 1.2 = 11.7 px, one step under S (12.5 px), on the same 1/1.2 scale.
- **Prompt size** is gone. The message box uses the Text size, still never under 16 px on a touch screen. A stored Prompt size is ignored.
- **Width** gains Fluid: Narrow | Normal | Wide | Fluid. With Fluid, the text and the message box fill the page column between the navigator (minimap or contents) and the right pane. Narrow, Normal and Wide keep their measure.
- At every width, the message box and the queue now start to the right of the navigator's column. Before, the message box (full width since #1172) was drawn over the minimap. The navigator publishes its column as `--nav-reserve` on the chat's `.reading` root.

Measured in the browser (Storybook `Features/Shell/Home › Chat`, minimap on): the message box's left edge and the text's left edge are right of the minimap's right edge.

_Screenshots for this report stay in the repository's private archive._
