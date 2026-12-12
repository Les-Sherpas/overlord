# Chat thread: follows its end, full width by default

- **Follows the end.** While the view is at the bottom (or within 8 px of it), the thread stays there as content streams, rows open or close, images and diagrams lay out, or the window or a pane resizes. A ResizeObserver pins the end after layout and before paint, so nothing shows late and drifts. Scrolling up stops it and shows **Latest**, which jumps back and follows again. Sending a message and opening or switching to a thread land on the end.
- **Full width.** Settings → Reading → Width now defaults to **Fluid**: replies, tool rows and the prompt box fill the column up to the right pane. Code blocks and tables scroll inside their own box. Narrow, Normal and Wide still cap the line for anyone who wants a measure.

## Width

_Screenshots for this report stay in the repository's private archive._

At 1000 px the open pane covers the chat as an overlay, so the chat keeps its width.

## Following the end

Measured in the browser, each sample taken after two frames: while streaming, the distance from the bottom stayed at 0 px for 4 s. After a 600 px scroll up, the view kept the same `scrollTop` while the content grew by 1.8k px. After a click on Latest, the distance went back to 0 and stayed there as rows kept coming.
