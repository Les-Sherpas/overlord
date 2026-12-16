# Dashboard grid keeps drag and resize in a narrow dock

The grid collapsed to one column, with no grips, whenever the dock was narrower than 28 rem. The dock defaults to 384 px, so a default dock never had drag or resize. Now the grid collapses only in the phone sheet (dock `mode` sheet), at any width and text size. A card with no stored cell opens both columns wide, so a narrow dock does not squeeze it.

| | 384 px dock |
|---|---|
| Before | ![before](dashboard-grid-collapse/before-384.png) 0 grips, one column |
| After | ![after](dashboard-grid-collapse/after-384.png) 4 grips, two columns (the story stores a one-column-wide layout, so those cards are 176 px) |

Wide dock after: ![after 1440](dashboard-grid-collapse/after-1440.png)

Captured in headless WebKit from the `Dashboard` stories.
