# Chantiers card on the Dashboard

An optional card at the top of the Dashboard lists the steps still to do of a markdown file the owner keeps (`## Title` per chantier, `- [ ]` to do, `- [~]` doing with an optional ` · 40%`). The circle before a step ticks it: its line moves to the done file under the same title, the row closes up, and the toast offers Undo for six seconds. A field under the steps adds `- [ ] text` (Enter) under the chosen chantier, or under the default section (Settings → Panel, `To do` by default), added when missing. A step carrying `[ticket:<slug>]` is ticked by overlordd once that ticket is closed. The card shows only once Settings → Panel → Chantiers file and Chantiers done file are both set. Stories are fixtures, no live data.

| Light | Dark |
|---|---|
| ![](chantiers-card/light.png) | ![](chantiers-card/dark.png) |
